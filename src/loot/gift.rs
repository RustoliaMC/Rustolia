//! VanillaGiftLoot and GiveGiftToHero.getLootTableToThrow. Each table
//! has one pool with exactly one roll and no luck-dependent weights.
use crate::player_data::Item;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use std::io;

#[derive(Clone, Copy)]
enum Pool {
    Items(&'static [&'static str]),
    Arrows,
    Wool,
}

#[derive(Clone, Copy)]
pub(crate) struct Gift(pub(crate) &'static str, Pool);

use Pool::Items;

const BABY: Gift = Gift("baby", Items(&["poppy"]));
const UNEMPLOYED: Gift = Gift("unemployed", Items(&["wheat_seeds"]));
const PROFESSIONS: [Gift; 13] = [
    Gift(
        "armorer",
        Items(&[
            "chainmail_helmet",
            "chainmail_chestplate",
            "chainmail_leggings",
            "chainmail_boots",
        ]),
    ),
    Gift(
        "butcher",
        Items(&[
            "cooked_rabbit",
            "cooked_chicken",
            "cooked_porkchop",
            "cooked_beef",
            "cooked_mutton",
        ]),
    ),
    Gift("cartographer", Items(&["map", "paper"])),
    Gift("cleric", Items(&["redstone", "lapis_lazuli"])),
    Gift("farmer", Items(&["bread", "pumpkin_pie", "cookie"])),
    Gift("fisherman", Items(&["cod", "salmon"])),
    Gift("fletcher", Pool::Arrows),
    Gift("leatherworker", Items(&["leather"])),
    Gift("librarian", Items(&["book"])),
    Gift("mason", Items(&["clay"])),
    Gift("shepherd", Pool::Wool),
    Gift(
        "toolsmith",
        Items(&["stone_pickaxe", "stone_axe", "stone_hoe", "stone_shovel"]),
    ),
    Gift(
        "weaponsmith",
        Items(&["stone_axe", "golden_axe", "iron_axe"]),
    ),
];

impl Gift {
    pub(crate) fn all() -> impl Iterator<Item = Self> {
        PROFESSIONS.into_iter().chain([BABY, UNEMPLOYED])
    }

    pub(crate) fn for_villager(profession: &str, baby: bool) -> Self {
        if baby {
            return BABY;
        }
        let job = profession.strip_prefix("minecraft:");
        PROFESSIONS
            .into_iter()
            .find(|gift| Some(gift.0) == job)
            .unwrap_or(UNEMPLOYED)
    }

    pub(crate) fn roll(
        self,
        random: &mut impl RandomSource,
        registry: &RegistrySnapshot,
    ) -> io::Result<Vec<Item>> {
        let item = match self.1 {
            Pool::Items(items) => {
                // LootPool.addRandomItem skips selection for a sole entry.
                let i = if items.len() == 1 {
                    0
                } else {
                    random.next_bounded(items.len() as i32) as usize
                };
                Item::new(&format!("minecraft:{}", items[i]), 1)?
            }
            Pool::Wool => {
                // ColorCollection.asList is in DyeColor ID order.
                Item::new(crate::mobs::wool_item(random.next_bounded(16) as u8), 1)?
            }
            Pool::Arrows => {
                const POTIONS: [&str; 13] = [
                    "swiftness",
                    "slowness",
                    "strength",
                    "healing",
                    "harming",
                    "leaping",
                    "regeneration",
                    "fire_resistance",
                    "water_breathing",
                    "invisibility",
                    "night_vision",
                    "weakness",
                    "poison",
                ];
                // The ordinary arrow weighs 26. Each tipped arrow weighs
                // one and has its own set_count(0..=1) before set_potion.
                let index = random.next_bounded(26 + POTIONS.len() as i32) - 26;
                if index < 0 {
                    Item::new("minecraft:arrow", 1)?
                } else if random.next_bounded(2) == 0 {
                    return Ok(Vec::new());
                } else {
                    let mut item = Item::new("minecraft:tipped_arrow", 1)?;
                    item.set_potion(POTIONS[index as usize], registry)?;
                    item
                }
            }
        };
        Ok(vec![item])
    }
}

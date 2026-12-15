//! VanillaArchaeologyLoot. Every table selects one item from a single
//! weighted pool. Keep the entry order and the original random bound.
use crate::player_data::Item;
use crate::protocol::invalid;
use crate::random::RandomSource;
use crate::registry::RegistrySnapshot;
use std::io;

const WELL: &str = "minecraft:archaeology/desert_well";
const PYRAMID: &str = "minecraft:archaeology/desert_pyramid";
const COMMON: &str = "minecraft:archaeology/trail_ruins_common";
const RARE: &str = "minecraft:archaeology/trail_ruins_rare";
const WARM: &str = "minecraft:archaeology/ocean_ruin_warm";
const COLD: &str = "minecraft:archaeology/ocean_ruin_cold";

pub(crate) const TABLES: [&str; 6] = [WELL, PYRAMID, COMMON, RARE, WARM, COLD];

pub(crate) fn roll(
    rng: &mut impl RandomSource,
    table: &str,
    registry: &RegistrySnapshot,
) -> io::Result<Item> {
    // The first n entries have weight two, the remainder have weight one.
    let (entries, doubled): (&[&str], usize) = match table {
        WELL => (
            &[
                "arms_up_pottery_sherd",
                "brewer_pottery_sherd",
                "brick",
                "emerald",
                "stick",
                "suspicious_stew",
            ],
            2,
        ),
        PYRAMID => (
            &[
                "archer_pottery_sherd",
                "miner_pottery_sherd",
                "prize_pottery_sherd",
                "skull_pottery_sherd",
                "diamond",
                "tnt",
                "gunpowder",
                "emerald",
            ],
            0,
        ),
        COMMON => (
            &[
                "emerald",
                "wheat",
                "wooden_hoe",
                "clay",
                "brick",
                "yellow_dye",
                "blue_dye",
                "light_blue_dye",
                "white_dye",
                "orange_dye",
                "red_candle",
                "green_candle",
                "purple_candle",
                "brown_candle",
                "magenta_stained_glass_pane",
                "pink_stained_glass_pane",
                "blue_stained_glass_pane",
                "light_blue_stained_glass_pane",
                "red_stained_glass_pane",
                "yellow_stained_glass_pane",
                "purple_stained_glass_pane",
                "spruce_hanging_sign",
                "oak_hanging_sign",
                "gold_nugget",
                "coal",
                "wheat_seeds",
                "beetroot_seeds",
                "dead_bush",
                "flower_pot",
                "string",
                "lead",
            ],
            14,
        ),
        RARE => (
            &[
                "burn_pottery_sherd",
                "danger_pottery_sherd",
                "friend_pottery_sherd",
                "heart_pottery_sherd",
                "heartbreak_pottery_sherd",
                "howl_pottery_sherd",
                "sheaf_pottery_sherd",
                "wayfinder_armor_trim_smithing_template",
                "raiser_armor_trim_smithing_template",
                "shaper_armor_trim_smithing_template",
                "host_armor_trim_smithing_template",
                "music_disc_relic",
            ],
            0,
        ),
        COLD | WARM => {
            let rare = if table == WARM {
                [
                    "angler_pottery_sherd",
                    "shelter_pottery_sherd",
                    "snort_pottery_sherd",
                    "sniffer_egg",
                    "iron_axe",
                ]
            } else {
                [
                    "blade_pottery_sherd",
                    "explorer_pottery_sherd",
                    "mourner_pottery_sherd",
                    "plenty_pottery_sherd",
                    "iron_axe",
                ]
            };
            let common = ["emerald", "wheat", "wooden_hoe", "coal", "gold_nugget"];
            let draw = rng.next_bounded(15) as usize;
            let key = if draw < 5 {
                rare[draw]
            } else {
                common[(draw - 5) / 2]
            };
            let item = Item::new(key, 1)?;
            crate::menu::metadata(registry, &item)?;
            return Ok(item);
        }
        _ => return Err(invalid("unknown archaeology table")),
    };
    let draw = rng.next_bounded((entries.len() + doubled) as i32) as usize;
    let name = entries[if draw < doubled * 2 {
        draw / 2
    } else {
        draw - doubled
    }];
    let mut item = Item::new(name, 1)?;
    if name == "suspicious_stew" {
        item.set_stew_effect(super::treasure::stew_effect(rng, false)?)?;
    }
    crate::menu::metadata(registry, &item)?;
    Ok(item)
}

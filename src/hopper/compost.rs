//! Vanilla Item.Properties.compostable assignments and the five
//! ContextIntProviders.COMPOSTABLE_* weights in the active server.
use crate::chunk::BlockState;

pub(crate) const ID: &str = "minecraft:composter";

pub(crate) fn level(state: &BlockState) -> Option<u8> {
    if *state.name() != ID {
        return None;
    }
    match state.property("level")?.to_string_lossy().as_str() {
        "0" => Some(0),
        "1" => Some(1),
        "2" => Some(2),
        "3" => Some(3),
        "4" => Some(4),
        "5" => Some(5),
        "6" => Some(6),
        "7" => Some(7),
        "8" => Some(8),
        _ => None,
    }
}

pub(crate) fn state(level: u8) -> BlockState {
    BlockState::new(ID).with_property("level", level.to_string().as_str())
}

pub(crate) fn chance(item: &str) -> Option<i32> {
    Some(match item.strip_prefix("minecraft:")? {
        "oak_sapling"
        | "spruce_sapling"
        | "birch_sapling"
        | "jungle_sapling"
        | "acacia_sapling"
        | "cherry_sapling"
        | "dark_oak_sapling"
        | "pale_oak_sapling"
        | "mangrove_propagule"
        | "poplar_sapling"
        | "mangrove_roots"
        | "oak_leaves"
        | "spruce_leaves"
        | "birch_leaves"
        | "jungle_leaves"
        | "acacia_leaves"
        | "cherry_leaves"
        | "dark_oak_leaves"
        | "pale_oak_leaves"
        | "mangrove_leaves"
        | "red_poplar_leaves"
        | "orange_poplar_leaves"
        | "yellow_poplar_leaves"
        | "azalea_leaves"
        | "short_grass"
        | "bush"
        | "red_shrub"
        | "firefly_bush"
        | "dry_short_grass"
        | "dry_tall_grass"
        | "seagrass"
        | "kelp"
        | "pink_petals"
        | "wildflowers"
        | "leaf_litter"
        | "moss_carpet"
        | "pale_moss_carpet"
        | "pale_hanging_moss"
        | "hanging_roots"
        | "small_dripleaf"
        | "cactus_flower"
        | "wheat_seeds"
        | "dried_kelp"
        | "pumpkin_seeds"
        | "melon_seeds"
        | "torchflower_seeds"
        | "pitcher_pod"
        | "beetroot_seeds"
        | "sweet_berries"
        | "glow_berries" => 30,
        "flowering_azalea_leaves"
        | "nether_sprouts"
        | "weeping_vines"
        | "twisting_vines"
        | "sugar_cane"
        | "cactus"
        | "vine"
        | "glow_lichen"
        | "tall_grass"
        | "dried_kelp_block"
        | "melon_slice" => 50,
        "fern" | "azalea" | "sea_pickle" | "dandelion" | "open_eyeblossom"
        | "closed_eyeblossom" | "poppy" | "blue_orchid" | "allium" | "azure_bluet"
        | "red_tulip" | "orange_tulip" | "white_tulip" | "pink_tulip" | "oxeye_daisy"
        | "cornflower" | "lily_of_the_valley" | "wither_rose" | "spore_blossom"
        | "brown_mushroom" | "red_mushroom" | "shelf_mushroom" | "crimson_fungus"
        | "warped_fungus" | "crimson_roots" | "warped_roots" | "moss_block" | "pale_moss_block"
        | "big_dripleaf" | "pumpkin" | "carved_pumpkin" | "mushroom_stem" | "melon"
        | "lily_pad" | "sunflower" | "lilac" | "rose_bush" | "peony" | "large_fern" | "apple"
        | "wheat" | "cocoa_beans" | "nether_wart" | "carrot" | "potato" | "beetroot"
        | "shroomlight" => 65,
        "flowering_azalea"
        | "torchflower"
        | "pitcher_plant"
        | "brown_mushroom_block"
        | "red_mushroom_block"
        | "hay_block"
        | "nether_wart_block"
        | "warped_wart_block"
        | "bread"
        | "straw_bed"
        | "cookie"
        | "baked_potato" => 85,
        "cake" | "pumpkin_pie" => 100,
        _ => return None,
    })
}

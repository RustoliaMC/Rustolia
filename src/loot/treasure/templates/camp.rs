//! VanillaChestLoot.abandonedCampLootTables. The final rolls are ordinary
//! weighted entries, with the local biome filtered before drawing a route.
use super::{
    Pool,
    Reward::{self, *},
};

#[derive(Clone, Copy)]
pub(crate) struct MapReward {
    pub item: &'static str,
    pub target: &'static str,
    pub name: Option<&'static str>,
    pub exclude: Option<&'static str>,
    pub zoom: u8,
}

pub(super) const BURIED: Reward = Map(MapReward {
    item: "minecraft:buried_treasure_map",
    target: "minecraft:buried_treasure",
    name: None,
    exclude: None,
    zoom: 1,
});

const fn camp(biome: &'static str, target: &'static str, name: &'static str) -> Reward {
    Map(MapReward {
        item: "minecraft:abandoned_camp_map",
        target,
        name: Some(name),
        exclude: Some(biome),
        zoom: 2,
    })
}

const fn explorer(item: &'static str, target: &'static str) -> Reward {
    Map(MapReward {
        item,
        target,
        name: None,
        exclude: None,
        zoom: 2,
    })
}

const CAMPS: &[(i32, Reward)] = &[
    (
        1,
        camp(
            "minecraft:bamboo_jungle",
            "minecraft:abandoned_camp_bamboo_jungle",
            "filled_map.bamboo_camp_map",
        ),
    ),
    (
        1,
        camp(
            "minecraft:cherry_grove",
            "minecraft:abandoned_camp_cherry_grove",
            "filled_map.cherry_grove_camp_map",
        ),
    ),
    (
        1,
        camp(
            "minecraft:birch_forest",
            "minecraft:abandoned_camp_birch_forest",
            "filled_map.birch_forest_camp_map",
        ),
    ),
    (
        1,
        camp(
            "minecraft:dappled_forest",
            "minecraft:abandoned_camp_dappled_forest",
            "filled_map.dappled_forest_camp_map",
        ),
    ),
    (
        1,
        camp(
            "minecraft:flower_forest",
            "minecraft:abandoned_camp_flower_forest",
            "filled_map.flower_forest_camp_map",
        ),
    ),
    (
        1,
        camp(
            "minecraft:pale_garden",
            "minecraft:abandoned_camp_pale_garden",
            "filled_map.pale_garden_camp_map",
        ),
    ),
    (
        1,
        camp(
            "minecraft:swamp",
            "minecraft:abandoned_camp_swamp",
            "filled_map.swamp_camp_map",
        ),
    ),
    (
        1,
        camp(
            "minecraft:windswept_forest",
            "minecraft:abandoned_camp_windswept_forest",
            "filled_map.windswept_forest_camp_map",
        ),
    ),
];

pub(crate) fn camp_names() -> impl Iterator<Item = &'static str> {
    CAMPS.iter().filter_map(|(_, reward)| match reward {
        Map(map) => map.name,
        _ => None,
    })
}

pub(super) const BARREL: &[Pool] = &[
    Pool(
        4,
        8,
        &[
            (1, Stack("arrow", 1, 3)),
            (1, Stack("bone", 2, 4)),
            (1, Stack("bowl", 1, 2)),
            (1, Stack("bread", 1, 3)),
            (1, Stack("coal", 2, 4)),
            (1, One("cobweb")),
            (1, Stack("glass_bottle", 1, 3)),
            (1, Stack("leather", 1, 3)),
            (1, Stack("rabbit_hide", 1, 4)),
            (1, Stack("string", 1, 2)),
            (1, Stack("wheat", 1, 4)),
            (1, Stack("white_candle", 1, 3)),
            (1, Stack("white_cushion", 1, 2)),
            (1, Stack("straw_bed", 2, 4)),
        ],
    ),
    Pool(
        1,
        1,
        &[
            (1, One("bundle")),
            (1, One("wooden_axe")),
            (1, One("fishing_rod")),
        ],
    ),
];

pub(super) const COMMON: &[Pool] = &[
    Pool(
        4,
        6,
        &[
            (1, Stack("arrow", 4, 4)),
            (1, One("map")),
            (1, Stack("bone", 2, 4)),
            (1, One("cobweb")),
            (1, One("compass")),
            (1, Stack("map", 1, 2)),
            (1, Stack("gunpowder", 2, 4)),
            (1, One("fishing_rod")),
            (1, One("flint_and_steel")),
            (1, Stack("glass_bottle", 1, 4)),
            (1, Stack("lead", 1, 3)),
            (1, Stack("leather", 1, 4)),
            (1, One("bundle")),
            (1, Stack("rabbit_hide", 1, 4)),
            (1, One("saddle")),
            (1, Stack("white_candle", 1, 3)),
        ],
    ),
    Pool(
        2,
        2,
        &[
            (1, One("bow")),
            (1, One("bucket")),
            (1, One("copper_axe")),
            (1, One("copper_boots")),
            (1, One("copper_chestplate")),
            (1, One("copper_leggings")),
            (1, One("copper_spear")),
            (1, One("copper_sword")),
            (1, One("spyglass")),
            (1, One("shears")),
        ],
    ),
    Pool(1, 1, CAMPS),
];

pub(super) const SECRET: &[Pool] = &[
    Pool(
        2,
        2,
        &[
            (1, One("diamond")),
            (1, Potion("potion", "minecraft:healing", 1, 1)),
            (1, Potion("potion", "minecraft:leaping", 1, 1)),
            (1, Potion("potion", "minecraft:night_vision", 1, 1)),
            (1, Potion("potion", "minecraft:swiftness", 1, 1)),
        ],
    ),
    Pool(
        4,
        6,
        &[
            (1, One("map")),
            (1, Stack("copper_ingot", 1, 2)),
            (1, Stack("gold_ingot", 1, 2)),
            (1, One("iron_ingot")),
        ],
    ),
    Pool(
        0,
        1,
        &[
            (1, One("iron_axe")),
            (1, One("iron_boots")),
            (1, One("iron_leggings")),
            (1, One("iron_spear")),
        ],
    ),
    Pool(
        1,
        1,
        &[
            (
                1,
                explorer(
                    "minecraft:buried_ancient_city_map",
                    "minecraft:ancient_city",
                ),
            ),
            (
                1,
                explorer(
                    "minecraft:buried_trial_chambers_map",
                    "minecraft:trial_chambers",
                ),
            ),
            (
                1,
                explorer("minecraft:buried_mineshaft_map", "minecraft:mineshaft"),
            ),
            (
                1,
                explorer("minecraft:desert_pyramid_map", "minecraft:desert_pyramid"),
            ),
            (
                1,
                explorer("minecraft:jungle_pyramid_map", "minecraft:jungle_pyramid"),
            ),
            (
                1,
                explorer(
                    "minecraft:warm_ocean_ruins_map",
                    "minecraft:ocean_ruin_warm",
                ),
            ),
            (
                1,
                explorer("minecraft:woodland_mansion_map", "minecraft:mansion"),
            ),
        ],
    ),
];

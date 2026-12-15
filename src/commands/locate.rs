//! Vanilla structure identifiers and structure tags from the pinned registry.
//! A valid key can have no placement in the source world's generator.
use super::{Command, CommandError, UNKNOWN, stopwatch_id};

pub(crate) const BIOME: &str = "minecraft:worldgen/biome";

pub(super) fn parse(args: &str, origin: [f64; 3]) -> Result<Command, CommandError> {
    let (kind, key) = args.split_once(' ').ok_or(UNKNOWN)?;
    let id = key.strip_prefix('#').unwrap_or(key);
    if id.is_empty() {
        return Err(UNKNOWN);
    }
    let mut name = stopwatch_id(id).ok_or(CommandError("Invalid resource identifier"))?;
    if key.starts_with('#') {
        name.insert(0, '#');
    }
    let origin = origin.map(|v| v.floor() as i32);
    match kind {
        "structure" => Ok(Command::Locate {
            structure: name,
            origin,
        }),
        "biome" => Ok(Command::LocateBiome {
            biome: name,
            origin,
        }),
        _ => Err(UNKNOWN),
    }
}

pub(crate) fn targets(name: &str) -> Option<&'static [&'static str]> {
    if let Some(key) = name.strip_prefix('#') {
        return TAGS
            .iter()
            .find_map(|&(tag, entries)| (tag == key).then_some(entries));
    }
    STRUCTURES
        .iter()
        .find(|&&id| id == name)
        .map(std::slice::from_ref)
}

pub(super) const STRUCTURES: &[&str] = &[
    "minecraft:abandoned_camp_bamboo_jungle",
    "minecraft:abandoned_camp_birch_forest",
    "minecraft:abandoned_camp_cherry_grove",
    "minecraft:abandoned_camp_dappled_forest",
    "minecraft:abandoned_camp_flower_forest",
    "minecraft:abandoned_camp_forest",
    "minecraft:abandoned_camp_meadow",
    "minecraft:abandoned_camp_old_growth_birch_forest",
    "minecraft:abandoned_camp_old_growth_pine_taiga",
    "minecraft:abandoned_camp_old_growth_spruce_taiga",
    "minecraft:abandoned_camp_pale_garden",
    "minecraft:abandoned_camp_savanna",
    "minecraft:abandoned_camp_snowy_taiga",
    "minecraft:abandoned_camp_sparse_jungle",
    "minecraft:abandoned_camp_swamp",
    "minecraft:abandoned_camp_taiga",
    "minecraft:abandoned_camp_windswept_forest",
    "minecraft:abandoned_camp_wooded_badlands",
    "minecraft:ancient_city",
    "minecraft:bastion_remnant",
    "minecraft:buried_treasure",
    "minecraft:desert_pyramid",
    "minecraft:end_city",
    "minecraft:fortress",
    "minecraft:igloo",
    "minecraft:jungle_pyramid",
    "minecraft:mansion",
    "minecraft:mineshaft",
    "minecraft:mineshaft_mesa",
    "minecraft:monument",
    "minecraft:nether_fossil",
    "minecraft:ocean_ruin_cold",
    "minecraft:ocean_ruin_warm",
    "minecraft:pillager_outpost",
    "minecraft:ruined_portal",
    "minecraft:ruined_portal_desert",
    "minecraft:ruined_portal_jungle",
    "minecraft:ruined_portal_mountain",
    "minecraft:ruined_portal_nether",
    "minecraft:ruined_portal_ocean",
    "minecraft:ruined_portal_swamp",
    "minecraft:shipwreck",
    "minecraft:shipwreck_beached",
    "minecraft:stronghold",
    "minecraft:swamp_hut",
    "minecraft:trail_ruins",
    "minecraft:trial_chambers",
    "minecraft:village_desert",
    "minecraft:village_plains",
    "minecraft:village_savanna",
    "minecraft:village_snowy",
    "minecraft:village_taiga",
];

pub(super) const TAGS: &[(&str, &[&str])] = &[
    (
        "minecraft:abandoned_camp",
        &[
            "minecraft:abandoned_camp_bamboo_jungle",
            "minecraft:abandoned_camp_birch_forest",
            "minecraft:abandoned_camp_cherry_grove",
            "minecraft:abandoned_camp_dappled_forest",
            "minecraft:abandoned_camp_flower_forest",
            "minecraft:abandoned_camp_forest",
            "minecraft:abandoned_camp_meadow",
            "minecraft:abandoned_camp_old_growth_birch_forest",
            "minecraft:abandoned_camp_old_growth_pine_taiga",
            "minecraft:abandoned_camp_old_growth_spruce_taiga",
            "minecraft:abandoned_camp_pale_garden",
            "minecraft:abandoned_camp_savanna",
            "minecraft:abandoned_camp_snowy_taiga",
            "minecraft:abandoned_camp_sparse_jungle",
            "minecraft:abandoned_camp_swamp",
            "minecraft:abandoned_camp_taiga",
            "minecraft:abandoned_camp_windswept_forest",
            "minecraft:abandoned_camp_wooded_badlands",
        ],
    ),
    ("minecraft:cats_spawn_as_black", &["minecraft:swamp_hut"]),
    ("minecraft:cats_spawn_in", &["minecraft:swamp_hut"]),
    (
        "minecraft:dolphin_located",
        &[
            "minecraft:ocean_ruin_cold",
            "minecraft:ocean_ruin_warm",
            "minecraft:shipwreck",
            "minecraft:shipwreck_beached",
        ],
    ),
    ("minecraft:eye_of_ender_located", &["minecraft:stronghold"]),
    (
        "minecraft:mineshaft",
        &["minecraft:mineshaft", "minecraft:mineshaft_mesa"],
    ),
    (
        "minecraft:ocean_ruin",
        &["minecraft:ocean_ruin_cold", "minecraft:ocean_ruin_warm"],
    ),
    (
        "minecraft:on_abandoned_camp_bamboo_jungle",
        &["minecraft:abandoned_camp_bamboo_jungle"],
    ),
    (
        "minecraft:on_abandoned_camp_birch_forest",
        &["minecraft:abandoned_camp_birch_forest"],
    ),
    (
        "minecraft:on_abandoned_camp_cherry_grove",
        &["minecraft:abandoned_camp_cherry_grove"],
    ),
    (
        "minecraft:on_abandoned_camp_dappled_forest",
        &["minecraft:abandoned_camp_dappled_forest"],
    ),
    (
        "minecraft:on_abandoned_camp_flower_forest",
        &["minecraft:abandoned_camp_flower_forest"],
    ),
    (
        "minecraft:on_abandoned_camp_pale_garden",
        &["minecraft:abandoned_camp_pale_garden"],
    ),
    (
        "minecraft:on_abandoned_camp_swamp",
        &["minecraft:abandoned_camp_swamp"],
    ),
    (
        "minecraft:on_abandoned_camp_windswept_forest",
        &["minecraft:abandoned_camp_windswept_forest"],
    ),
    (
        "minecraft:on_ancient_city_maps",
        &["minecraft:ancient_city"],
    ),
    (
        "minecraft:on_buried_trial_chambers_maps",
        &["minecraft:trial_chambers"],
    ),
    (
        "minecraft:on_desert_pyramid_maps",
        &["minecraft:desert_pyramid"],
    ),
    (
        "minecraft:on_desert_village_maps",
        &["minecraft:village_desert"],
    ),
    (
        "minecraft:on_jungle_pyramid_maps",
        &["minecraft:jungle_pyramid"],
    ),
    ("minecraft:on_mineshaft_maps", &["minecraft:mineshaft"]),
    ("minecraft:on_ocean_monument_maps", &["minecraft:monument"]),
    (
        "minecraft:on_ocean_ruin_warm_maps",
        &["minecraft:ocean_ruin_warm"],
    ),
    (
        "minecraft:on_plains_village_maps",
        &["minecraft:village_plains"],
    ),
    (
        "minecraft:on_savanna_village_maps",
        &["minecraft:village_savanna"],
    ),
    (
        "minecraft:on_snowy_village_maps",
        &["minecraft:village_snowy"],
    ),
    ("minecraft:on_swamp_hut_maps", &["minecraft:swamp_hut"]),
    (
        "minecraft:on_taiga_village_maps",
        &["minecraft:village_taiga"],
    ),
    ("minecraft:on_treasure_maps", &["minecraft:buried_treasure"]),
    ("minecraft:on_woodland_mansion_maps", &["minecraft:mansion"]),
    (
        "minecraft:ruined_portal",
        &[
            "minecraft:ruined_portal_desert",
            "minecraft:ruined_portal_jungle",
            "minecraft:ruined_portal_mountain",
            "minecraft:ruined_portal_nether",
            "minecraft:ruined_portal_ocean",
            "minecraft:ruined_portal",
            "minecraft:ruined_portal_swamp",
        ],
    ),
    (
        "minecraft:shipwreck",
        &["minecraft:shipwreck", "minecraft:shipwreck_beached"],
    ),
    (
        "minecraft:village",
        &[
            "minecraft:village_plains",
            "minecraft:village_desert",
            "minecraft:village_savanna",
            "minecraft:village_snowy",
            "minecraft:village_taiga",
        ],
    ),
];

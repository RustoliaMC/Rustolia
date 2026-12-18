//! Registry keys and generated structure snapshots.
use super::super::configuration::Value;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BoundingBox {
    pub min: [f64; 3],
    pub max: [f64; 3],
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StructureType(pub String);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Structure {
    pub key: String,
    pub structure_type: StructureType,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructurePiece {
    pub bounding_box: BoundingBox,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GeneratedStructure {
    pub bounding_box: BoundingBox,
    pub structure: Structure,
    pub pieces: Vec<StructurePiece>,
    pub persistent_data: BTreeMap<String, Value>,
}

impl StructureType {
    pub const BURIED_TREASURE: &'static str = "minecraft:buried_treasure";
    pub const DESERT_PYRAMID: &'static str = "minecraft:desert_pyramid";
    pub const END_CITY: &'static str = "minecraft:end_city";
    pub const FORTRESS: &'static str = "minecraft:fortress";
    pub const IGLOO: &'static str = "minecraft:igloo";
    pub const JIGSAW: &'static str = "minecraft:jigsaw";
    pub const JUNGLE_TEMPLE: &'static str = "minecraft:jungle_temple";
    pub const MINESHAFT: &'static str = "minecraft:mineshaft";
    pub const NETHER_FOSSIL: &'static str = "minecraft:nether_fossil";
    pub const OCEAN_MONUMENT: &'static str = "minecraft:ocean_monument";
    pub const OCEAN_RUIN: &'static str = "minecraft:ocean_ruin";
    pub const RUINED_PORTAL: &'static str = "minecraft:ruined_portal";
    pub const SHIPWRECK: &'static str = "minecraft:shipwreck";
    pub const STRONGHOLD: &'static str = "minecraft:stronghold";
    pub const SWAMP_HUT: &'static str = "minecraft:swamp_hut";
    pub const WOODLAND_MANSION: &'static str = "minecraft:woodland_mansion";
}

impl Structure {
    pub const ABANDONED_CAMP_BAMBOO_JUNGLE: &'static str = "minecraft:abandoned_camp_bamboo_jungle";
    pub const ABANDONED_CAMP_BIRCH_FOREST: &'static str = "minecraft:abandoned_camp_birch_forest";
    pub const ABANDONED_CAMP_CHERRY_GROVE: &'static str = "minecraft:abandoned_camp_cherry_grove";
    pub const ABANDONED_CAMP_DAPPLED_FOREST: &'static str =
        "minecraft:abandoned_camp_dappled_forest";
    pub const ABANDONED_CAMP_FLOWER_FOREST: &'static str = "minecraft:abandoned_camp_flower_forest";
    pub const ABANDONED_CAMP_FOREST: &'static str = "minecraft:abandoned_camp_forest";
    pub const ABANDONED_CAMP_MEADOW: &'static str = "minecraft:abandoned_camp_meadow";
    pub const ABANDONED_CAMP_OLD_GROWTH_BIRCH_FOREST: &'static str =
        "minecraft:abandoned_camp_old_growth_birch_forest";
    pub const ABANDONED_CAMP_OLD_GROWTH_PINE_TAIGA: &'static str =
        "minecraft:abandoned_camp_old_growth_pine_taiga";
    pub const ABANDONED_CAMP_OLD_GROWTH_SPRUCE_TAIGA: &'static str =
        "minecraft:abandoned_camp_old_growth_spruce_taiga";
    pub const ABANDONED_CAMP_PALE_GARDEN: &'static str = "minecraft:abandoned_camp_pale_garden";
    pub const ABANDONED_CAMP_SAVANNA: &'static str = "minecraft:abandoned_camp_savanna";
    pub const ABANDONED_CAMP_SNOWY_TAIGA: &'static str = "minecraft:abandoned_camp_snowy_taiga";
    pub const ABANDONED_CAMP_SPARSE_JUNGLE: &'static str = "minecraft:abandoned_camp_sparse_jungle";
    pub const ABANDONED_CAMP_SWAMP: &'static str = "minecraft:abandoned_camp_swamp";
    pub const ABANDONED_CAMP_TAIGA: &'static str = "minecraft:abandoned_camp_taiga";
    pub const ABANDONED_CAMP_WINDSWEPT_FOREST: &'static str =
        "minecraft:abandoned_camp_windswept_forest";
    pub const ABANDONED_CAMP_WOODED_BADLANDS: &'static str =
        "minecraft:abandoned_camp_wooded_badlands";
    pub const ANCIENT_CITY: &'static str = "minecraft:ancient_city";
    pub const BASTION_REMNANT: &'static str = "minecraft:bastion_remnant";
    pub const BURIED_TREASURE: &'static str = "minecraft:buried_treasure";
    pub const DESERT_PYRAMID: &'static str = "minecraft:desert_pyramid";
    pub const END_CITY: &'static str = "minecraft:end_city";
    pub const FORTRESS: &'static str = "minecraft:fortress";
    pub const IGLOO: &'static str = "minecraft:igloo";
    pub const JUNGLE_PYRAMID: &'static str = "minecraft:jungle_pyramid";
    pub const MANSION: &'static str = "minecraft:mansion";
    pub const MINESHAFT: &'static str = "minecraft:mineshaft";
    pub const MINESHAFT_MESA: &'static str = "minecraft:mineshaft_mesa";
    pub const MONUMENT: &'static str = "minecraft:monument";
    pub const NETHER_FOSSIL: &'static str = "minecraft:nether_fossil";
    pub const OCEAN_RUIN_COLD: &'static str = "minecraft:ocean_ruin_cold";
    pub const OCEAN_RUIN_WARM: &'static str = "minecraft:ocean_ruin_warm";
    pub const PILLAGER_OUTPOST: &'static str = "minecraft:pillager_outpost";
    pub const RUINED_PORTAL: &'static str = "minecraft:ruined_portal";
    pub const RUINED_PORTAL_DESERT: &'static str = "minecraft:ruined_portal_desert";
    pub const RUINED_PORTAL_JUNGLE: &'static str = "minecraft:ruined_portal_jungle";
    pub const RUINED_PORTAL_MOUNTAIN: &'static str = "minecraft:ruined_portal_mountain";
    pub const RUINED_PORTAL_NETHER: &'static str = "minecraft:ruined_portal_nether";
    pub const RUINED_PORTAL_OCEAN: &'static str = "minecraft:ruined_portal_ocean";
    pub const RUINED_PORTAL_SWAMP: &'static str = "minecraft:ruined_portal_swamp";
    pub const SHIPWRECK: &'static str = "minecraft:shipwreck";
    pub const SHIPWRECK_BEACHED: &'static str = "minecraft:shipwreck_beached";
    pub const STRONGHOLD: &'static str = "minecraft:stronghold";
    pub const SWAMP_HUT: &'static str = "minecraft:swamp_hut";
    pub const TRAIL_RUINS: &'static str = "minecraft:trail_ruins";
    pub const TRIAL_CHAMBERS: &'static str = "minecraft:trial_chambers";
    pub const VILLAGE_DESERT: &'static str = "minecraft:village_desert";
    pub const VILLAGE_PLAINS: &'static str = "minecraft:village_plains";
    pub const VILLAGE_SAVANNA: &'static str = "minecraft:village_savanna";
    pub const VILLAGE_SNOWY: &'static str = "minecraft:village_snowy";
    pub const VILLAGE_TAIGA: &'static str = "minecraft:village_taiga";
}

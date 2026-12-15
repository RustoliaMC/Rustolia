//! Builtin registry keys and registry dispatch order.

use crate::{
    noise::{NoiseError, NoiseStack},
    random::PositionalRandomFactory,
    worldgen_density::synth::NoiseParameters,
};

macro_rules! keys {
    ($name:ident { $($key:ident => $id:literal),+ $(,)? }) => {
        pub struct $name;

        impl $name {
            $(pub const $key: &'static str = concat!("minecraft:", $id);)+

            pub const ALL: &'static [&'static str] = &[$(Self::$key),+];

            pub fn bootstrap<E>(mut register: impl FnMut(&'static str) -> Result<(), E>) -> Result<&'static str, E> {
                for &key in Self::ALL {
                    register(key)?;
                }
                Ok(*Self::ALL.last().unwrap())
            }

            pub fn get(id: &str) -> Option<&'static str> {
                let id = super::identifier(id)?;
                Self::ALL.iter().copied().find(|&key| key == id)
            }
        }
    };
}

keys! { Noises {
    TEMPERATURE => "temperature",
    VEGETATION => "vegetation",
    CONTINENTALNESS => "continentalness",
    EROSION => "erosion",
    TEMPERATURE_LARGE => "temperature_large",
    VEGETATION_LARGE => "vegetation_large",
    CONTINENTALNESS_LARGE => "continentalness_large",
    EROSION_LARGE => "erosion_large",
    RIDGE => "ridge",
    SHIFT => "offset",
    TEMPERATURE_NETHER => "nether/temperature",
    VEGETATION_NETHER => "nether/vegetation",
    AQUIFER_BARRIER => "aquifer_barrier",
    AQUIFER_FLUID_LEVEL_FLOODEDNESS => "aquifer_fluid_level_floodedness",
    AQUIFER_LAVA => "aquifer_lava",
    AQUIFER_FLUID_LEVEL_SPREAD => "aquifer_fluid_level_spread",
    PILLAR => "pillar",
    PILLAR_RARENESS => "pillar_rareness",
    PILLAR_THICKNESS => "pillar_thickness",
    SPAGHETTI_2D => "spaghetti_2d",
    SPAGHETTI_2D_ELEVATION => "spaghetti_2d_elevation",
    SPAGHETTI_2D_MODULATOR => "spaghetti_2d_modulator",
    SPAGHETTI_2D_THICKNESS => "spaghetti_2d_thickness",
    SPAGHETTI_3D_1 => "spaghetti_3d_1",
    SPAGHETTI_3D_2 => "spaghetti_3d_2",
    SPAGHETTI_3D_RARITY => "spaghetti_3d_rarity",
    SPAGHETTI_3D_THICKNESS => "spaghetti_3d_thickness",
    SPAGHETTI_ROUGHNESS => "spaghetti_roughness",
    SPAGHETTI_ROUGHNESS_MODULATOR => "spaghetti_roughness_modulator",
    CAVE_ENTRANCE => "cave_entrance",
    CAVE_LAYER => "cave_layer",
    CAVE_CHEESE => "cave_cheese",
    ORE_VEININESS => "ore_veininess",
    ORE_VEIN_A => "ore_vein_a",
    ORE_VEIN_B => "ore_vein_b",
    ORE_GAP => "ore_gap",
    NOODLE => "noodle",
    NOODLE_THICKNESS => "noodle_thickness",
    NOODLE_RIDGE_A => "noodle_ridge_a",
    NOODLE_RIDGE_B => "noodle_ridge_b",
    JAGGED => "jagged",
    SURFACE => "surface",
    SURFACE_SECONDARY => "surface_secondary",
    CLAY_BANDS_OFFSET => "clay_bands_offset",
    BADLANDS_PILLAR => "badlands_pillar",
    BADLANDS_PILLAR_ROOF => "badlands_pillar_roof",
    BADLANDS_SURFACE => "badlands_surface",
    ICEBERG_PILLAR => "iceberg_pillar",
    ICEBERG_PILLAR_ROOF => "iceberg_pillar_roof",
    ICEBERG_SURFACE => "iceberg_surface",
    SULFUR_CAVE_GRADIENT => "sulfur_cave_gradient",
    SWAMP => "surface_swamp",
    CALCITE => "calcite",
    GRAVEL => "gravel",
    POWDER_SNOW => "powder_snow",
    PACKED_ICE => "packed_ice",
    ICE => "ice",
    SOUL_SAND_LAYER => "soul_sand_layer",
    GRAVEL_LAYER => "gravel_layer",
    PATCH => "patch",
    SMALL_PATCH => "small_patch",
    NETHERRACK => "netherrack",
    NETHER_WART => "nether_wart",
    NETHER_STATE_SELECTOR => "nether_state_selector",
} }

keys! { BuiltinStructures {
    PILLAGER_OUTPOST => "pillager_outpost",
    MINESHAFT => "mineshaft",
    MINESHAFT_MESA => "mineshaft_mesa",
    WOODLAND_MANSION => "mansion",
    JUNGLE_TEMPLE => "jungle_pyramid",
    DESERT_PYRAMID => "desert_pyramid",
    IGLOO => "igloo",
    SHIPWRECK => "shipwreck",
    SHIPWRECK_BEACHED => "shipwreck_beached",
    SWAMP_HUT => "swamp_hut",
    STRONGHOLD => "stronghold",
    OCEAN_MONUMENT => "monument",
    OCEAN_RUIN_COLD => "ocean_ruin_cold",
    OCEAN_RUIN_WARM => "ocean_ruin_warm",
    FORTRESS => "fortress",
    NETHER_FOSSIL => "nether_fossil",
    END_CITY => "end_city",
    BURIED_TREASURE => "buried_treasure",
    BASTION_REMNANT => "bastion_remnant",
    VILLAGE_PLAINS => "village_plains",
    VILLAGE_DESERT => "village_desert",
    VILLAGE_SAVANNA => "village_savanna",
    VILLAGE_SNOWY => "village_snowy",
    VILLAGE_TAIGA => "village_taiga",
    RUINED_PORTAL_STANDARD => "ruined_portal",
    RUINED_PORTAL_DESERT => "ruined_portal_desert",
    RUINED_PORTAL_JUNGLE => "ruined_portal_jungle",
    RUINED_PORTAL_SWAMP => "ruined_portal_swamp",
    RUINED_PORTAL_MOUNTAIN => "ruined_portal_mountain",
    RUINED_PORTAL_OCEAN => "ruined_portal_ocean",
    RUINED_PORTAL_NETHER => "ruined_portal_nether",
    ANCIENT_CITY => "ancient_city",
    TRAIL_RUINS => "trail_ruins",
    TRIAL_CHAMBERS => "trial_chambers",
    ABANDONED_CAMP_BAMBOO_JUNGLE => "abandoned_camp_bamboo_jungle",
    ABANDONED_CAMP_BIRCH_FOREST => "abandoned_camp_birch_forest",
    ABANDONED_CAMP_CHERRY_GROVE => "abandoned_camp_cherry_grove",
    ABANDONED_CAMP_DAPPLED_FOREST => "abandoned_camp_dappled_forest",
    ABANDONED_CAMP_FLOWER_FOREST => "abandoned_camp_flower_forest",
    ABANDONED_CAMP_FOREST => "abandoned_camp_forest",
    ABANDONED_CAMP_MEADOW => "abandoned_camp_meadow",
    ABANDONED_CAMP_OLD_GROWTH_BIRCH_FOREST => "abandoned_camp_old_growth_birch_forest",
    ABANDONED_CAMP_OLD_GROWTH_PINE_TAIGA => "abandoned_camp_old_growth_pine_taiga",
    ABANDONED_CAMP_OLD_GROWTH_SPRUCE_TAIGA => "abandoned_camp_old_growth_spruce_taiga",
    ABANDONED_CAMP_PALE_GARDEN => "abandoned_camp_pale_garden",
    ABANDONED_CAMP_SAVANNA => "abandoned_camp_savanna",
    ABANDONED_CAMP_SNOWY_TAIGA => "abandoned_camp_snowy_taiga",
    ABANDONED_CAMP_SPARSE_JUNGLE => "abandoned_camp_sparse_jungle",
    ABANDONED_CAMP_SWAMP => "abandoned_camp_swamp",
    ABANDONED_CAMP_TAIGA => "abandoned_camp_taiga",
    ABANDONED_CAMP_WINDSWEPT_FOREST => "abandoned_camp_windswept_forest",
    ABANDONED_CAMP_WOODED_BADLANDS => "abandoned_camp_wooded_badlands",
} }

keys! { BuiltinStructureSets {
    VILLAGES => "villages",
    DESERT_PYRAMIDS => "desert_pyramids",
    IGLOOS => "igloos",
    JUNGLE_TEMPLES => "jungle_temples",
    SWAMP_HUTS => "swamp_huts",
    PILLAGER_OUTPOSTS => "pillager_outposts",
    OCEAN_MONUMENTS => "ocean_monuments",
    WOODLAND_MANSIONS => "woodland_mansions",
    BURIED_TREASURES => "buried_treasures",
    MINESHAFTS => "mineshafts",
    RUINED_PORTALS => "ruined_portals",
    SHIPWRECKS => "shipwrecks",
    OCEAN_RUINS => "ocean_ruins",
    NETHER_COMPLEXES => "nether_complexes",
    NETHER_FOSSILS => "nether_fossils",
    END_CITIES => "end_cities",
    ANCIENT_CITIES => "ancient_cities",
    STRONGHOLDS => "strongholds",
    TRAIL_RUINS => "trail_ruins",
    TRIAL_CHAMBERS => "trial_chambers",
    ABANDONED_CAMP => "abandoned_camp",
} }

keys! { FeatureSizeType {
    TWO_LAYERS_FEATURE_SIZE => "two_layers_feature_size",
    THREE_LAYERS_FEATURE_SIZE => "three_layers_feature_size",
} }

keys! { FoliagePlacerType {
    BLOB_FOLIAGE_PLACER => "blob_foliage_placer",
    SPRUCE_FOLIAGE_PLACER => "spruce_foliage_placer",
    PINE_FOLIAGE_PLACER => "pine_foliage_placer",
    ACACIA_FOLIAGE_PLACER => "acacia_foliage_placer",
    BUSH_FOLIAGE_PLACER => "bush_foliage_placer",
    FANCY_FOLIAGE_PLACER => "fancy_foliage_placer",
    MEGA_JUNGLE_FOLIAGE_PLACER => "jungle_foliage_placer",
    MEGA_PINE_FOLIAGE_PLACER => "mega_pine_foliage_placer",
    DARK_OAK_FOLIAGE_PLACER => "dark_oak_foliage_placer",
    RANDOM_SPREAD_FOLIAGE_PLACER => "random_spread_foliage_placer",
    CHERRY_FOLIAGE_PLACER => "cherry_foliage_placer",
    POPLAR_FOLIAGE_PLACER => "poplar_foliage_placer",
} }

keys! { RootPlacerType {
    MANGROVE_ROOT_PLACER => "mangrove_root_placer",
} }

keys! { TreeDecoratorType {
    TRUNK_VINE => "trunk_vine",
    LEAVE_VINE => "leave_vine",
    PALE_MOSS => "pale_moss",
    CREAKING_HEART => "creaking_heart",
    COCOA => "cocoa",
    SHELF_MUSHROOM => "shelf_mushroom",
    BEEHIVE => "beehive",
    ALTER_GROUND => "alter_ground",
    ATTACHED_TO_LEAVES => "attached_to_leaves",
    PLACE_ON_GROUND => "place_on_ground",
    ATTACHED_TO_LOGS => "attached_to_logs",
} }

keys! { TrunkPlacerType {
    STRAIGHT_TRUNK_PLACER => "straight_trunk_placer",
    FORKING_TRUNK_PLACER => "forking_trunk_placer",
    GIANT_TRUNK_PLACER => "giant_trunk_placer",
    MEGA_JUNGLE_TRUNK_PLACER => "mega_jungle_trunk_placer",
    DARK_OAK_TRUNK_PLACER => "dark_oak_trunk_placer",
    FANCY_TRUNK_PLACER => "fancy_trunk_placer",
    BENDING_TRUNK_PLACER => "bending_trunk_placer",
    UPWARDS_BRANCHING_TRUNK_PLACER => "upwards_branching_trunk_placer",
    CHERRY_TRUNK_PLACER => "cherry_trunk_placer",
    POPLAR_TRUNK_PLACER => "poplar_trunk_placer",
} }

keys! { BlockStateProviderTypes {
    COPY_PROPERTIES => "copy_properties",
    DUAL_NOISE => "dual_noise",
    NOISE => "noise",
    NOISE_THRESHOLD => "noise_threshold",
    RANDOM_BLOCK => "random_block",
    RANDOMIZED_INT => "randomized_int",
    ROTATED => "rotated",
    RULE_BASED => "rule_based",
    SIMPLE => "simple",
    WEIGHTED => "weighted",
} }

keys! { StructurePlacements {
    CONCENTRIC_RINGS => "concentric_rings",
    DIMENSION_ORIGIN => "dimension_origin",
    RANDOM_SPREAD => "random_spread",
} }

impl Noises {
    pub fn instantiate(
        key: &str,
        lookup: impl FnOnce(&str) -> Option<NoiseParameters>,
        factory: &impl PositionalRandomFactory,
    ) -> Result<Option<NoiseStack>, NoiseError> {
        let Some(id) = super::identifier(key) else {
            return Ok(None);
        };
        let Some(parameters) = lookup(&id) else {
            return Ok(None);
        };
        Ok(Some(
            parameters.build()?.create(&mut factory.from_hash_of(&id)),
        ))
    }
}

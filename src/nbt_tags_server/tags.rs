//! Tag builders and the built-in tag keys for each covered registry.

use super::resources::Identifier;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct TagEntry {
    pub id: Identifier,
    pub is_tag: bool,
    pub required: bool,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct TagBuilder {
    entries: Vec<TagEntry>,
    replace: bool,
}

impl TagBuilder {
    pub fn create() -> Self {
        Self::default()
    }

    pub fn build(&self) -> Vec<TagEntry> {
        self.entries.clone()
    }

    pub fn should_replace(&self) -> bool {
        self.replace
    }

    pub fn set_replace(&mut self, replace: bool) -> &mut Self {
        self.replace = replace;
        self
    }

    pub fn add(&mut self, entry: TagEntry) -> &mut Self {
        self.entries.push(entry);
        self
    }

    pub fn add_element(&mut self, id: Identifier) -> &mut Self {
        self.add(TagEntry {
            id,
            is_tag: false,
            required: true,
        })
    }

    pub fn add_optional_element(&mut self, id: Identifier) -> &mut Self {
        self.add(TagEntry {
            id,
            is_tag: false,
            required: false,
        })
    }

    pub fn add_tag(&mut self, id: Identifier) -> &mut Self {
        self.add(TagEntry {
            id,
            is_tag: true,
            required: true,
        })
    }

    pub fn add_optional_tag(&mut self, id: Identifier) -> &mut Self {
        self.add(TagEntry {
            id,
            is_tag: true,
            required: false,
        })
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct TagKey {
    pub registry: Identifier,
    pub location: Identifier,
}

impl TagKey {
    const fn vanilla(registry: &'static str, location: &'static str) -> Self {
        Self {
            registry: Identifier::vanilla(registry),
            location: Identifier::vanilla(location),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct BlockItemTagId {
    pub block: TagKey,
    pub item: TagKey,
}

impl BlockItemTagId {
    pub fn new(block: Identifier, item: Identifier) -> Self {
        Self {
            block: TagKey {
                registry: Identifier::vanilla("minecraft:block"),
                location: block,
            },
            item: TagKey {
                registry: Identifier::vanilla("minecraft:item"),
                location: item,
            },
        }
    }
    const fn vanilla(block: &'static str, item: &'static str) -> Self {
        Self {
            block: TagKey::vanilla("minecraft:block", block),
            item: TagKey::vanilla("minecraft:item", item),
        }
    }
}

macro_rules! registry {
    ($module:ident, $registry:literal, $($name:ident => $path:literal),+ $(,)?) => {
        pub mod $module {
            use super::TagKey;
            $(pub const $name: TagKey = TagKey::vanilla(concat!("minecraft:", $registry), concat!("minecraft:", $path));)+
            pub const ALL: &[(&str, TagKey)] = &[$((stringify!($name), $name)),+];
        }
    };
}

macro_rules! block_item_registry {
    ($($name:ident => ($block:literal, $item:literal)),+ $(,)?) => {
        pub mod block_item {
            use super::BlockItemTagId;
            $(pub const $name: BlockItemTagId = BlockItemTagId::vanilla(concat!("minecraft:", $block), concat!("minecraft:", $item));)+
            pub const ALL: &[(&str, BlockItemTagId)] = &[$((stringify!($name), $name)),+];
        }
    };
}

registry!(biome, "worldgen/biome",
    IS_DEEP_OCEAN => "is_deep_ocean",
    IS_OCEAN => "is_ocean",
    IS_BEACH => "is_beach",
    IS_RIVER => "is_river",
    IS_MOUNTAIN => "is_mountain",
    IS_BADLANDS => "is_badlands",
    IS_HILL => "is_hill",
    IS_TAIGA => "is_taiga",
    IS_JUNGLE => "is_jungle",
    IS_FOREST => "is_forest",
    IS_SAVANNA => "is_savanna",
    IS_OVERWORLD => "is_overworld",
    IS_NETHER => "is_nether",
    IS_END => "is_end",
    STRONGHOLD_BIASED_TO => "stronghold_biased_to",
    HAS_BURIED_TREASURE => "has_structure/buried_treasure",
    HAS_DESERT_PYRAMID => "has_structure/desert_pyramid",
    HAS_IGLOO => "has_structure/igloo",
    HAS_JUNGLE_TEMPLE => "has_structure/jungle_temple",
    HAS_MINESHAFT => "has_structure/mineshaft",
    HAS_MINESHAFT_MESA => "has_structure/mineshaft_mesa",
    HAS_OCEAN_MONUMENT => "has_structure/ocean_monument",
    HAS_OCEAN_RUIN_COLD => "has_structure/ocean_ruin_cold",
    HAS_OCEAN_RUIN_WARM => "has_structure/ocean_ruin_warm",
    HAS_PILLAGER_OUTPOST => "has_structure/pillager_outpost",
    HAS_RUINED_PORTAL_DESERT => "has_structure/ruined_portal_desert",
    HAS_RUINED_PORTAL_JUNGLE => "has_structure/ruined_portal_jungle",
    HAS_RUINED_PORTAL_OCEAN => "has_structure/ruined_portal_ocean",
    HAS_RUINED_PORTAL_SWAMP => "has_structure/ruined_portal_swamp",
    HAS_RUINED_PORTAL_MOUNTAIN => "has_structure/ruined_portal_mountain",
    HAS_RUINED_PORTAL_STANDARD => "has_structure/ruined_portal_standard",
    HAS_SHIPWRECK_BEACHED => "has_structure/shipwreck_beached",
    HAS_SHIPWRECK => "has_structure/shipwreck",
    HAS_STRONGHOLD => "has_structure/stronghold",
    HAS_TRIAL_CHAMBERS => "has_structure/trial_chambers",
    HAS_SWAMP_HUT => "has_structure/swamp_hut",
    HAS_VILLAGE_DESERT => "has_structure/village_desert",
    HAS_VILLAGE_PLAINS => "has_structure/village_plains",
    HAS_VILLAGE_SAVANNA => "has_structure/village_savanna",
    HAS_VILLAGE_SNOWY => "has_structure/village_snowy",
    HAS_VILLAGE_TAIGA => "has_structure/village_taiga",
    HAS_TRAIL_RUINS => "has_structure/trail_ruins",
    HAS_WOODLAND_MANSION => "has_structure/woodland_mansion",
    HAS_NETHER_FORTRESS => "has_structure/nether_fortress",
    HAS_NETHER_FOSSIL => "has_structure/nether_fossil",
    HAS_BASTION_REMNANT => "has_structure/bastion_remnant",
    HAS_ANCIENT_CITY => "has_structure/ancient_city",
    HAS_RUINED_PORTAL_NETHER => "has_structure/ruined_portal_nether",
    HAS_END_CITY => "has_structure/end_city",
    HAS_ABANDONED_CAMP_BAMBOO_JUNGLE => "has_structure/abandoned_camp_bamboo_jungle",
    HAS_ABANDONED_CAMP_BIRCH_FOREST => "has_structure/abandoned_camp_birch_forest",
    HAS_ABANDONED_CAMP_CHERRY_GROVE => "has_structure/abandoned_camp_cherry_grove",
    HAS_ABANDONED_CAMP_DAPPLED_FOREST => "has_structure/abandoned_camp_dappled_forest",
    HAS_ABANDONED_CAMP_FLOWER_FOREST => "has_structure/abandoned_camp_flower_forest",
    HAS_ABANDONED_CAMP_FOREST => "has_structure/abandoned_camp_forest",
    HAS_ABANDONED_CAMP_MEADOW => "has_structure/abandoned_camp_meadow",
    HAS_ABANDONED_CAMP_OLD_GROWTH_BIRCH_FOREST => "has_structure/abandoned_camp_old_growth_birch_forest",
    HAS_ABANDONED_CAMP_OLD_GROWTH_PINE_TAIGA => "has_structure/abandoned_camp_old_growth_pine_taiga",
    HAS_ABANDONED_CAMP_OLD_GROWTH_SPRUCE_TAIGA => "has_structure/abandoned_camp_old_growth_spruce_taiga",
    HAS_ABANDONED_CAMP_PALE_GARDEN => "has_structure/abandoned_camp_pale_garden",
    HAS_ABANDONED_CAMP_SAVANNA => "has_structure/abandoned_camp_savanna",
    HAS_ABANDONED_CAMP_SNOWY_TAIGA => "has_structure/abandoned_camp_snowy_taiga",
    HAS_ABANDONED_CAMP_SPARSE_JUNGLE => "has_structure/abandoned_camp_sparse_jungle",
    HAS_ABANDONED_CAMP_SWAMP => "has_structure/abandoned_camp_swamp",
    HAS_ABANDONED_CAMP_TAIGA => "has_structure/abandoned_camp_taiga",
    HAS_ABANDONED_CAMP_WINDSWEPT_FOREST => "has_structure/abandoned_camp_windswept_forest",
    HAS_ABANDONED_CAMP_WOODED_BADLANDS => "has_structure/abandoned_camp_wooded_badlands",
    REQUIRED_OCEAN_MONUMENT_SURROUNDING => "required_ocean_monument_surrounding",
    MINESHAFT_BLOCKING => "mineshaft_blocking",
    WATER_ON_MAP_OUTLINES => "water_on_map_outlines",
    PRODUCES_CORALS_FROM_BONEMEAL => "produces_corals_from_bonemeal",
    WITHOUT_ZOMBIE_SIEGES => "without_zombie_sieges",
    WITHOUT_WANDERING_TRADER_SPAWNS => "without_wandering_trader_spawns",
    SPAWNS_COLD_VARIANT_FROGS => "spawns_cold_variant_frogs",
    SPAWNS_WARM_VARIANT_FROGS => "spawns_warm_variant_frogs",
    SPAWNS_COLD_VARIANT_FARM_ANIMALS => "spawns_cold_variant_farm_animals",
    SPAWNS_WARM_VARIANT_FARM_ANIMALS => "spawns_warm_variant_farm_animals",
    SPAWNS_GOLD_RABBITS => "spawns_gold_rabbits",
    SPAWNS_WHITE_RABBITS => "spawns_white_rabbits",
    REDUCED_WATER_AMBIENT_SPAWNS => "reduce_water_ambient_spawns",
    ALLOWS_TROPICAL_FISH_SPAWNS_AT_ANY_HEIGHT => "allows_tropical_fish_spawns_at_any_height",
    POLAR_BEARS_SPAWN_ON_ALTERNATE_BLOCKS => "polar_bears_spawn_on_alternate_blocks",
    MORE_FREQUENT_DROWNED_SPAWNS => "more_frequent_drowned_spawns",
    ALLOWS_SURFACE_SLIME_SPAWNS => "allows_surface_slime_spawns",
    SPAWNS_SNOW_FOXES => "spawns_snow_foxes",
    SPAWNS_CORAL_VARIANT_ZOMBIE_NAUTILUS => "spawns_coral_variant_zombie_nautilus",
);

registry!(feature, "worldgen/feature",
    CAN_SPAWN_FROM_BONE_MEAL => "can_spawn_from_bone_meal",
);

registry!(flat_level_generator_preset, "worldgen/flat_level_generator_preset",
    VISIBLE => "visible",
);

registry!(game_event, "game_event",
    VIBRATIONS => "vibrations",
    WARDEN_CAN_LISTEN => "warden_can_listen",
    SHRIEKER_CAN_LISTEN => "shrieker_can_listen",
    IGNORE_VIBRATIONS_SNEAKING => "ignore_vibrations_sneaking",
    ALLAY_CAN_LISTEN => "allay_can_listen",
);

registry!(instrument, "instrument",
    REGULAR_GOAT_HORNS => "regular_goat_horns",
    SCREAMING_GOAT_HORNS => "screaming_goat_horns",
    GOAT_HORNS => "goat_horns",
);

registry!(poi_type, "point_of_interest_type",
    ACQUIRABLE_JOB_SITE => "acquirable_job_site",
    VILLAGE => "village",
    BEE_HOME => "bee_home",
);

registry!(potion, "potion",
    TRADEABLE => "tradeable",
    DOUSES_FIRE => "douses_fire",
    HURTS_WATER_SENSITIVE_ENTITIES => "hurts_water_sensitive_entities",
    EXTINGUISHES_ENTITIES => "extinguishes_entities",
    REHYDRATES_AXOLOTLS => "rehydrates_axolotls",
);

registry!(structure, "worldgen/structure",
    EYE_OF_ENDER_LOCATED => "eye_of_ender_located",
    DOLPHIN_LOCATED => "dolphin_located",
    ON_WOODLAND_MANSION_MAPS => "on_woodland_mansion_maps",
    ON_OCEAN_MONUMENT_MAPS => "on_ocean_monument_maps",
    ON_SAVANNA_VILLAGE_MAPS => "on_savanna_village_maps",
    ON_DESERT_VILLAGE_MAPS => "on_desert_village_maps",
    ON_PLAINS_VILLAGE_MAPS => "on_plains_village_maps",
    ON_TAIGA_VILLAGE_MAPS => "on_taiga_village_maps",
    ON_SNOWY_VILLAGE_MAPS => "on_snowy_village_maps",
    ON_JUNGLE_PYRAMID_MAPS => "on_jungle_pyramid_maps",
    ON_SWAMP_HUT_MAPS => "on_swamp_hut_maps",
    ON_TREASURE_MAPS => "on_treasure_maps",
    ON_BURIED_TRIAL_CHAMBERS_MAPS => "on_buried_trial_chambers_maps",
    ON_ANCIENT_CITY_MAPS => "on_ancient_city_maps",
    ON_MINESHAFT_MAPS => "on_mineshaft_maps",
    ON_DESERT_PYRAMID_MAPS => "on_desert_pyramid_maps",
    ON_OCEAN_RUIN_WARM_MAPS => "on_ocean_ruin_warm_maps",
    CATS_SPAWN_IN => "cats_spawn_in",
    CATS_SPAWN_AS_BLACK => "cats_spawn_as_black",
    VILLAGE => "village",
    MINESHAFT => "mineshaft",
    SHIPWRECK => "shipwreck",
    RUINED_PORTAL => "ruined_portal",
    OCEAN_RUIN => "ocean_ruin",
    ABANDONED_CAMP => "abandoned_camp",
    ON_ABANDONED_CAMP_BAMBOO_JUNGLE_MAPS => "on_abandoned_camp_bamboo_jungle",
    ON_ABANDONED_CAMP_CHERRY_GROVE_MAPS => "on_abandoned_camp_cherry_grove",
    ON_ABANDONED_CAMP_BIRCH_FOREST_MAPS => "on_abandoned_camp_birch_forest",
    ON_ABANDONED_CAMP_DAPPLED_FOREST_MAPS => "on_abandoned_camp_dappled_forest",
    ON_ABANDONED_CAMP_FLOWER_FOREST_MAPS => "on_abandoned_camp_flower_forest",
    ON_ABANDONED_CAMP_PALE_GARDEN_MAPS => "on_abandoned_camp_pale_garden",
    ON_ABANDONED_CAMP_SWAMP_MAPS => "on_abandoned_camp_swamp",
    ON_ABANDONED_CAMP_WINDSWEPT_FOREST_MAPS => "on_abandoned_camp_windswept_forest",
);

registry!(timeline, "timeline",
    UNIVERSAL => "universal",
    IN_OVERWORLD => "in_overworld",
    IN_NETHER => "in_nether",
    IN_END => "in_end",
);

registry!(world_preset, "worldgen/world_preset",
    NORMAL => "normal",
    EXTENDED => "extended",
);

block_item_registry!(
    WOOL => ("wool", "wool"),
    PLANKS => ("planks", "planks"),
    STONE_BRICKS => ("stone_bricks", "stone_bricks"),
    WOODEN_BUTTONS => ("wooden_buttons", "wooden_buttons"),
    STONE_BUTTONS => ("stone_buttons", "stone_buttons"),
    BUTTONS => ("buttons", "buttons"),
    WOOL_CARPETS => ("wool_carpets", "wool_carpets"),
    WOODEN_DOORS => ("wooden_doors", "wooden_doors"),
    WOODEN_STAIRS => ("wooden_stairs", "wooden_stairs"),
    WOODEN_SLABS => ("wooden_slabs", "wooden_slabs"),
    WOODEN_FENCES => ("wooden_fences", "wooden_fences"),
    FENCE_GATES => ("fence_gates", "fence_gates"),
    WOODEN_PRESSURE_PLATES => ("wooden_pressure_plates", "wooden_pressure_plates"),
    DOORS => ("doors", "doors"),
    SAPLINGS => ("saplings", "saplings"),
    BAMBOO_BLOCKS => ("bamboo_blocks", "bamboo_blocks"),
    OAK_LOGS => ("oak_logs", "oak_logs"),
    DARK_OAK_LOGS => ("dark_oak_logs", "dark_oak_logs"),
    PALE_OAK_LOGS => ("pale_oak_logs", "pale_oak_logs"),
    BIRCH_LOGS => ("birch_logs", "birch_logs"),
    ACACIA_LOGS => ("acacia_logs", "acacia_logs"),
    SPRUCE_LOGS => ("spruce_logs", "spruce_logs"),
    MANGROVE_LOGS => ("mangrove_logs", "mangrove_logs"),
    POPLAR_LOGS => ("poplar_logs", "poplar_logs"),
    JUNGLE_LOGS => ("jungle_logs", "jungle_logs"),
    CHERRY_LOGS => ("cherry_logs", "cherry_logs"),
    CRIMSON_STEMS => ("crimson_stems", "crimson_stems"),
    WARPED_STEMS => ("warped_stems", "warped_stems"),
    WART_BLOCKS => ("wart_blocks", "wart_blocks"),
    LOGS_THAT_BURN => ("logs_that_burn", "logs_that_burn"),
    LOGS => ("logs", "logs"),
    SAND => ("sand", "sand"),
    SMELTS_TO_GLASS => ("smelts_to_glass", "smelts_to_glass"),
    SLABS => ("slabs", "slabs"),
    WALLS => ("walls", "walls"),
    STAIRS => ("stairs", "stairs"),
    ANVIL => ("anvil", "anvil"),
    RAILS => ("rails", "rails"),
    LEAVES => ("leaves", "leaves"),
    WOODEN_TRAPDOORS => ("wooden_trapdoors", "wooden_trapdoors"),
    TRAPDOORS => ("trapdoors", "trapdoors"),
    SMALL_FLOWERS => ("small_flowers", "small_flowers"),
    FLOWERS => ("flowers", "flowers"),
    BEDS => ("beds", "beds"),
    FENCES => ("fences", "fences"),
    SOUL_FIRE_BASE_BLOCKS => ("soul_fire_base_blocks", "soul_fire_base_blocks"),
    CANDLES => ("candles", "candles"),
    DAMPENS_VIBRATIONS => ("dampens_vibrations", "dampens_vibrations"),
    GOLD_ORES => ("gold_ores", "gold_ores"),
    IRON_ORES => ("iron_ores", "iron_ores"),
    DIAMOND_ORES => ("diamond_ores", "diamond_ores"),
    REDSTONE_ORES => ("redstone_ores", "redstone_ores"),
    LAPIS_ORES => ("lapis_ores", "lapis_ores"),
    COAL_ORES => ("coal_ores", "coal_ores"),
    EMERALD_ORES => ("emerald_ores", "emerald_ores"),
    COPPER_ORES => ("copper_ores", "copper_ores"),
    ORES => ("ores", "ores"),
    DIRT => ("dirt", "dirt"),
    MUD => ("mud", "mud"),
    MOSS_BLOCKS => ("moss_blocks", "moss_blocks"),
    GRASS_BLOCKS => ("grass_blocks", "grass_blocks"),
    TERRACOTTA => ("terracotta", "terracotta"),
    GLAZED_TERRACOTTA => ("glazed_terracotta", "glazed_terracotta"),
    CONCRETE => ("concrete", "concrete"),
    CONCRETE_STAIRS => ("concrete_stairs", "concrete_stairs"),
    CONCRETE_SLABS => ("concrete_slabs", "concrete_slabs"),
    CONCRETE_POWDERS => ("concrete_powders", "concrete_powders"),
    COMPLETES_FIND_TREE_TUTORIAL => ("completes_find_tree_tutorial", "completes_find_tree_tutorial"),
    SHULKER_BOXES => ("shulker_boxes", "shulker_boxes"),
    COPPER_CHESTS => ("copper_chests", "copper_chests"),
    LIGHTNING_RODS => ("lightning_rods", "lightning_rods"),
    COPPER_GOLEM_STATUES => ("copper_golem_statues", "copper_golem_statues"),
    COPPER => ("copper", "copper"),
    CHAINS => ("chains", "chains"),
    WOODEN_SHELVES => ("wooden_shelves", "wooden_shelves"),
    LANTERNS => ("lanterns", "lanterns"),
    BARS => ("bars", "bars"),
    WOOL_STAIRS => ("wool_stairs", "wool_stairs"),
    WOOL_SLABS => ("wool_slabs", "wool_slabs"),
    SKULLS => ("skulls", "skulls"),
    SIGNS => ("standing_signs", "signs"),
    HANGING_SIGNS => ("ceiling_hanging_signs", "hanging_signs"),
    BEE_FOOD => ("bee_attractive", "bee_food"),
);

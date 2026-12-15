//! Rename tables from the Canvas version registrations.

pub(super) const RECIPE_2100: &[(&str, &str)] =
    &[("minecraft:sugar", "minecraft:sugar_from_sugar_cane")];

pub(super) const ADVANCEMENT_2100: &[(&str, &str)] = &[(
    "minecraft:recipes/misc/sugar",
    "minecraft:recipes/misc/sugar_from_sugar_cane",
)];

pub(super) const BEEHIVE: &[(&str, &str)] = &[("minecraft:bee_hive", "minecraft:beehive")];

pub(super) const ADVANCEMENT_2503: &[(&str, &str)] = &[(
    "minecraft:recipes/misc/composter",
    "minecraft:recipes/decorations/composter",
)];

pub(super) const FUNGUS: &[(&str, &str)] = &[
    ("minecraft:warped_fungi", "minecraft:warped_fungus"),
    ("minecraft:crimson_fungi", "minecraft:crimson_fungus"),
];

pub(super) const ITEM_2509: &[(&str, &str)] = &[(
    "minecraft:zombie_pigman_spawn_egg",
    "minecraft:zombified_piglin_spawn_egg",
)];

pub(super) const ENTITY_2509: &[(&str, &str)] =
    &[("minecraft:zombie_pigman", "minecraft:zombified_piglin")];

pub(super) const JIGSAW_FACING: &[(&str, &str)] = &[
    ("down", "down_south"),
    ("up", "up_north"),
    ("north", "north_up"),
    ("south", "south_up"),
    ("west", "west_up"),
    ("east", "east_up"),
];

pub(super) const ATTRIBUTES: &[(&str, &str)] = &[
    ("generic.maxHealth", "minecraft:generic.max_health"),
    ("Max Health", "minecraft:generic.max_health"),
    (
        "zombie.spawnReinforcements",
        "minecraft:zombie.spawn_reinforcements",
    ),
    (
        "Spawn Reinforcements Chance",
        "minecraft:zombie.spawn_reinforcements",
    ),
    ("horse.jumpStrength", "minecraft:horse.jump_strength"),
    ("Jump Strength", "minecraft:horse.jump_strength"),
    ("generic.followRange", "minecraft:generic.follow_range"),
    ("Follow Range", "minecraft:generic.follow_range"),
    (
        "generic.knockbackResistance",
        "minecraft:generic.knockback_resistance",
    ),
    (
        "Knockback Resistance",
        "minecraft:generic.knockback_resistance",
    ),
    ("generic.movementSpeed", "minecraft:generic.movement_speed"),
    ("Movement Speed", "minecraft:generic.movement_speed"),
    ("generic.flyingSpeed", "minecraft:generic.flying_speed"),
    ("Flying Speed", "minecraft:generic.flying_speed"),
    ("generic.attackDamage", "minecraft:generic.attack_damage"),
    (
        "generic.attackKnockback",
        "minecraft:generic.attack_knockback",
    ),
    ("generic.attackSpeed", "minecraft:generic.attack_speed"),
    (
        "generic.armorToughness",
        "minecraft:generic.armor_toughness",
    ),
];

pub(super) const ITEM_2528: &[(&str, &str)] = &[
    ("minecraft:soul_fire_torch", "minecraft:soul_torch"),
    ("minecraft:soul_fire_lantern", "minecraft:soul_lantern"),
];

pub(super) const BLOCK_2528: &[(&str, &str)] = &[
    ("minecraft:soul_fire_torch", "minecraft:soul_torch"),
    (
        "minecraft:soul_fire_wall_torch",
        "minecraft:soul_wall_torch",
    ),
    ("minecraft:soul_fire_lantern", "minecraft:soul_lantern"),
];

pub(super) const BIOME_2552: &[(&str, &str)] = &[("minecraft:nether", "minecraft:nether_wastes")];

pub(super) const BIOME_2553: &[(&str, &str)] = &[
    ("minecraft:extreme_hills", "minecraft:mountains"),
    ("minecraft:swampland", "minecraft:swamp"),
    ("minecraft:hell", "minecraft:nether_wastes"),
    ("minecraft:sky", "minecraft:the_end"),
    ("minecraft:ice_flats", "minecraft:snowy_tundra"),
    ("minecraft:ice_mountains", "minecraft:snowy_mountains"),
    ("minecraft:mushroom_island", "minecraft:mushroom_fields"),
    (
        "minecraft:mushroom_island_shore",
        "minecraft:mushroom_field_shore",
    ),
    ("minecraft:beaches", "minecraft:beach"),
    ("minecraft:forest_hills", "minecraft:wooded_hills"),
    ("minecraft:smaller_extreme_hills", "minecraft:mountain_edge"),
    ("minecraft:stone_beach", "minecraft:stone_shore"),
    ("minecraft:cold_beach", "minecraft:snowy_beach"),
    ("minecraft:roofed_forest", "minecraft:dark_forest"),
    ("minecraft:taiga_cold", "minecraft:snowy_taiga"),
    ("minecraft:taiga_cold_hills", "minecraft:snowy_taiga_hills"),
    ("minecraft:redwood_taiga", "minecraft:giant_tree_taiga"),
    (
        "minecraft:redwood_taiga_hills",
        "minecraft:giant_tree_taiga_hills",
    ),
    (
        "minecraft:extreme_hills_with_trees",
        "minecraft:wooded_mountains",
    ),
    ("minecraft:savanna_rock", "minecraft:savanna_plateau"),
    ("minecraft:mesa", "minecraft:badlands"),
    ("minecraft:mesa_rock", "minecraft:wooded_badlands_plateau"),
    ("minecraft:mesa_clear_rock", "minecraft:badlands_plateau"),
    ("minecraft:sky_island_low", "minecraft:small_end_islands"),
    ("minecraft:sky_island_medium", "minecraft:end_midlands"),
    ("minecraft:sky_island_high", "minecraft:end_highlands"),
    ("minecraft:sky_island_barren", "minecraft:end_barrens"),
    ("minecraft:void", "minecraft:the_void"),
    ("minecraft:mutated_plains", "minecraft:sunflower_plains"),
    ("minecraft:mutated_desert", "minecraft:desert_lakes"),
    (
        "minecraft:mutated_extreme_hills",
        "minecraft:gravelly_mountains",
    ),
    ("minecraft:mutated_forest", "minecraft:flower_forest"),
    ("minecraft:mutated_taiga", "minecraft:taiga_mountains"),
    ("minecraft:mutated_swampland", "minecraft:swamp_hills"),
    ("minecraft:mutated_ice_flats", "minecraft:ice_spikes"),
    ("minecraft:mutated_jungle", "minecraft:modified_jungle"),
    (
        "minecraft:mutated_jungle_edge",
        "minecraft:modified_jungle_edge",
    ),
    (
        "minecraft:mutated_birch_forest",
        "minecraft:tall_birch_forest",
    ),
    (
        "minecraft:mutated_birch_forest_hills",
        "minecraft:tall_birch_hills",
    ),
    (
        "minecraft:mutated_roofed_forest",
        "minecraft:dark_forest_hills",
    ),
    (
        "minecraft:mutated_taiga_cold",
        "minecraft:snowy_taiga_mountains",
    ),
    (
        "minecraft:mutated_redwood_taiga",
        "minecraft:giant_spruce_taiga",
    ),
    (
        "minecraft:mutated_redwood_taiga_hills",
        "minecraft:giant_spruce_taiga_hills",
    ),
    (
        "minecraft:mutated_extreme_hills_with_trees",
        "minecraft:modified_gravelly_mountains",
    ),
    ("minecraft:mutated_savanna", "minecraft:shattered_savanna"),
    (
        "minecraft:mutated_savanna_rock",
        "minecraft:shattered_savanna_plateau",
    ),
    ("minecraft:mutated_mesa", "minecraft:eroded_badlands"),
    (
        "minecraft:mutated_mesa_rock",
        "minecraft:modified_wooded_badlands_plateau",
    ),
    (
        "minecraft:mutated_mesa_clear_rock",
        "minecraft:modified_badlands_plateau",
    ),
    ("minecraft:warm_deep_ocean", "minecraft:deep_warm_ocean"),
    (
        "minecraft:lukewarm_deep_ocean",
        "minecraft:deep_lukewarm_ocean",
    ),
    ("minecraft:cold_deep_ocean", "minecraft:deep_cold_ocean"),
    ("minecraft:frozen_deep_ocean", "minecraft:deep_frozen_ocean"),
];

pub(super) const OPTIONS_2558: &[(&str, &str)] = &[("key_key.swapHands", "key_key.swapOffhand")];

pub(super) const PATH: &[(&str, &str)] = &[("minecraft:grass_path", "minecraft:dirt_path")];

pub(super) const COPPER_2690: &[(&str, &str)] = &[
    (
        "minecraft:weathered_copper_block",
        "minecraft:oxidized_copper_block",
    ),
    (
        "minecraft:semi_weathered_copper_block",
        "minecraft:weathered_copper_block",
    ),
    (
        "minecraft:lightly_weathered_copper_block",
        "minecraft:exposed_copper_block",
    ),
    (
        "minecraft:weathered_cut_copper",
        "minecraft:oxidized_cut_copper",
    ),
    (
        "minecraft:semi_weathered_cut_copper",
        "minecraft:weathered_cut_copper",
    ),
    (
        "minecraft:lightly_weathered_cut_copper",
        "minecraft:exposed_cut_copper",
    ),
    (
        "minecraft:weathered_cut_copper_stairs",
        "minecraft:oxidized_cut_copper_stairs",
    ),
    (
        "minecraft:semi_weathered_cut_copper_stairs",
        "minecraft:weathered_cut_copper_stairs",
    ),
    (
        "minecraft:lightly_weathered_cut_copper_stairs",
        "minecraft:exposed_cut_copper_stairs",
    ),
    (
        "minecraft:weathered_cut_copper_slab",
        "minecraft:oxidized_cut_copper_slab",
    ),
    (
        "minecraft:semi_weathered_cut_copper_slab",
        "minecraft:weathered_cut_copper_slab",
    ),
    (
        "minecraft:lightly_weathered_cut_copper_slab",
        "minecraft:exposed_cut_copper_slab",
    ),
    (
        "minecraft:waxed_semi_weathered_copper",
        "minecraft:waxed_weathered_copper",
    ),
    (
        "minecraft:waxed_lightly_weathered_copper",
        "minecraft:waxed_exposed_copper",
    ),
    (
        "minecraft:waxed_semi_weathered_cut_copper",
        "minecraft:waxed_weathered_cut_copper",
    ),
    (
        "minecraft:waxed_lightly_weathered_cut_copper",
        "minecraft:waxed_exposed_cut_copper",
    ),
    (
        "minecraft:waxed_semi_weathered_cut_copper_stairs",
        "minecraft:waxed_weathered_cut_copper_stairs",
    ),
    (
        "minecraft:waxed_lightly_weathered_cut_copper_stairs",
        "minecraft:waxed_exposed_cut_copper_stairs",
    ),
    (
        "minecraft:waxed_semi_weathered_cut_copper_slab",
        "minecraft:waxed_weathered_cut_copper_slab",
    ),
    (
        "minecraft:waxed_lightly_weathered_cut_copper_slab",
        "minecraft:waxed_exposed_cut_copper_slab",
    ),
];

pub(super) const COPPER_2691: &[(&str, &str)] = &[
    ("minecraft:waxed_copper", "minecraft:waxed_copper_block"),
    (
        "minecraft:oxidized_copper_block",
        "minecraft:oxidized_copper",
    ),
    (
        "minecraft:weathered_copper_block",
        "minecraft:weathered_copper",
    ),
    ("minecraft:exposed_copper_block", "minecraft:exposed_copper"),
];

pub(super) const DEEPSLATE: &[(&str, &str)] = &[
    ("minecraft:grimstone", "minecraft:deepslate"),
    (
        "minecraft:grimstone_slab",
        "minecraft:cobbled_deepslate_slab",
    ),
    (
        "minecraft:grimstone_stairs",
        "minecraft:cobbled_deepslate_stairs",
    ),
    (
        "minecraft:grimstone_wall",
        "minecraft:cobbled_deepslate_wall",
    ),
    (
        "minecraft:polished_grimstone",
        "minecraft:polished_deepslate",
    ),
    (
        "minecraft:polished_grimstone_slab",
        "minecraft:polished_deepslate_slab",
    ),
    (
        "minecraft:polished_grimstone_stairs",
        "minecraft:polished_deepslate_stairs",
    ),
    (
        "minecraft:polished_grimstone_wall",
        "minecraft:polished_deepslate_wall",
    ),
    ("minecraft:grimstone_tiles", "minecraft:deepslate_tiles"),
    (
        "minecraft:grimstone_tile_slab",
        "minecraft:deepslate_tile_slab",
    ),
    (
        "minecraft:grimstone_tile_stairs",
        "minecraft:deepslate_tile_stairs",
    ),
    (
        "minecraft:grimstone_tile_wall",
        "minecraft:deepslate_tile_wall",
    ),
    ("minecraft:grimstone_bricks", "minecraft:deepslate_bricks"),
    (
        "minecraft:grimstone_brick_slab",
        "minecraft:deepslate_brick_slab",
    ),
    (
        "minecraft:grimstone_brick_stairs",
        "minecraft:deepslate_brick_stairs",
    ),
    (
        "minecraft:grimstone_brick_wall",
        "minecraft:deepslate_brick_wall",
    ),
    (
        "minecraft:chiseled_grimstone",
        "minecraft:chiseled_deepslate",
    ),
];

pub(super) const VINES: &[(&str, &str)] = &[
    ("minecraft:cave_vines_head", "minecraft:cave_vines"),
    ("minecraft:cave_vines_body", "minecraft:cave_vines_plant"),
];

pub(super) const STATS_2710: &[(&str, &str)] =
    &[("minecraft:play_one_minute", "minecraft:play_time")];

pub(super) const AZALEA: &[(&str, &str)] = &[(
    "minecraft:azalea_leaves_flowers",
    "minecraft:flowering_azalea_leaves",
)];

pub(super) const BIOME_2838: &[(&str, &str)] = &[
    ("minecraft:badlands_plateau", "minecraft:badlands"),
    ("minecraft:bamboo_jungle_hills", "minecraft:bamboo_jungle"),
    ("minecraft:birch_forest_hills", "minecraft:birch_forest"),
    ("minecraft:dark_forest_hills", "minecraft:dark_forest"),
    ("minecraft:desert_hills", "minecraft:desert"),
    ("minecraft:desert_lakes", "minecraft:desert"),
    (
        "minecraft:giant_spruce_taiga_hills",
        "minecraft:old_growth_spruce_taiga",
    ),
    (
        "minecraft:giant_spruce_taiga",
        "minecraft:old_growth_spruce_taiga",
    ),
    (
        "minecraft:giant_tree_taiga_hills",
        "minecraft:old_growth_pine_taiga",
    ),
    (
        "minecraft:giant_tree_taiga",
        "minecraft:old_growth_pine_taiga",
    ),
    (
        "minecraft:gravelly_mountains",
        "minecraft:windswept_gravelly_hills",
    ),
    ("minecraft:jungle_edge", "minecraft:sparse_jungle"),
    ("minecraft:jungle_hills", "minecraft:jungle"),
    ("minecraft:modified_badlands_plateau", "minecraft:badlands"),
    (
        "minecraft:modified_gravelly_mountains",
        "minecraft:windswept_gravelly_hills",
    ),
    ("minecraft:modified_jungle_edge", "minecraft:sparse_jungle"),
    ("minecraft:modified_jungle", "minecraft:jungle"),
    (
        "minecraft:modified_wooded_badlands_plateau",
        "minecraft:wooded_badlands",
    ),
    ("minecraft:mountain_edge", "minecraft:windswept_hills"),
    ("minecraft:mountains", "minecraft:windswept_hills"),
    (
        "minecraft:mushroom_field_shore",
        "minecraft:mushroom_fields",
    ),
    ("minecraft:shattered_savanna", "minecraft:windswept_savanna"),
    (
        "minecraft:shattered_savanna_plateau",
        "minecraft:windswept_savanna",
    ),
    ("minecraft:snowy_mountains", "minecraft:snowy_plains"),
    ("minecraft:snowy_taiga_hills", "minecraft:snowy_taiga"),
    ("minecraft:snowy_taiga_mountains", "minecraft:snowy_taiga"),
    ("minecraft:snowy_tundra", "minecraft:snowy_plains"),
    ("minecraft:stone_shore", "minecraft:stony_shore"),
    ("minecraft:swamp_hills", "minecraft:swamp"),
    ("minecraft:taiga_hills", "minecraft:taiga"),
    ("minecraft:taiga_mountains", "minecraft:taiga"),
    (
        "minecraft:tall_birch_forest",
        "minecraft:old_growth_birch_forest",
    ),
    (
        "minecraft:tall_birch_hills",
        "minecraft:old_growth_birch_forest",
    ),
    (
        "minecraft:wooded_badlands_plateau",
        "minecraft:wooded_badlands",
    ),
    ("minecraft:wooded_hills", "minecraft:forest"),
    ("minecraft:wooded_mountains", "minecraft:windswept_forest"),
    ("minecraft:lofty_peaks", "minecraft:jagged_peaks"),
    ("minecraft:snowcapped_peaks", "minecraft:frozen_peaks"),
];

pub(super) const BIOME_2843: &[(&str, &str)] =
    &[("minecraft:deep_warm_ocean", "minecraft:warm_ocean")];

pub(super) const ADVANCEMENT_2846: &[(&str, &str)] = &[
    (
        "minecraft:husbandry/play_jukebox_in_meadows",
        "minecraft:adventure/play_jukebox_in_meadows",
    ),
    (
        "minecraft:adventure/caves_and_cliff",
        "minecraft:adventure/fall_from_world_height",
    ),
    (
        "minecraft:adventure/ride_strider_in_overworld_lava",
        "minecraft:nether/ride_strider_in_overworld_lava",
    ),
];

pub(super) const GAME_EVENTS: &[(&str, &str)] = &[
    ("minecraft:block_press", "minecraft:block_activate"),
    ("minecraft:block_switch", "minecraft:block_activate"),
    ("minecraft:block_unpress", "minecraft:block_deactivate"),
    ("minecraft:block_unswitch", "minecraft:block_deactivate"),
    ("minecraft:drinking_finish", "minecraft:drink"),
    ("minecraft:elytra_free_fall", "minecraft:elytra_glide"),
    ("minecraft:entity_damaged", "minecraft:entity_damage"),
    ("minecraft:entity_dying", "minecraft:entity_die"),
    ("minecraft:entity_killed", "minecraft:entity_die"),
    ("minecraft:mob_interact", "minecraft:entity_interact"),
    ("minecraft:ravager_roar", "minecraft:entity_roar"),
    ("minecraft:ring_bell", "minecraft:block_change"),
    ("minecraft:shulker_close", "minecraft:container_close"),
    ("minecraft:shulker_open", "minecraft:container_open"),
    ("minecraft:wolf_shaking", "minecraft:entity_shake"),
];

pub(super) const CAT_CRITERIA: &[(&str, &str)] = &[
    ("textures/entity/cat/tabby.png", "minecraft:tabby"),
    ("textures/entity/cat/black.png", "minecraft:black"),
    ("textures/entity/cat/red.png", "minecraft:red"),
    ("textures/entity/cat/siamese.png", "minecraft:siamese"),
    (
        "textures/entity/cat/british_shorthair.png",
        "minecraft:british",
    ),
    ("textures/entity/cat/calico.png", "minecraft:calico"),
    ("textures/entity/cat/persian.png", "minecraft:persian"),
    ("textures/entity/cat/ragdoll.png", "minecraft:ragdoll"),
    ("textures/entity/cat/white.png", "minecraft:white"),
    ("textures/entity/cat/jellie.png", "minecraft:jellie"),
    ("textures/entity/cat/all_black.png", "minecraft:all_black"),
];

pub(super) const CAT_3097: &[(&str, &str)] =
    &[("minecraft:british", "minecraft:british_shorthair")];

pub(super) const TILE_3438: &[(&str, &str)] =
    &[("minecraft:suspicious_sand", "minecraft:brushable_block")];

pub(super) const ITEM_3438: &[(&str, &str)] = &[
    (
        "minecraft:pottery_shard_archer",
        "minecraft:archer_pottery_shard",
    ),
    (
        "minecraft:pottery_shard_prize",
        "minecraft:prize_pottery_shard",
    ),
    (
        "minecraft:pottery_shard_arms_up",
        "minecraft:arms_up_pottery_shard",
    ),
    (
        "minecraft:pottery_shard_skull",
        "minecraft:skull_pottery_shard",
    ),
];

pub(super) const STATUS_3450: &[(&str, &str)] = &[
    ("minecraft:liquid_carvers", "minecraft:carvers"),
    ("minecraft:heightmaps", "minecraft:spawn"),
];
pub(super) const ITEM_3447: &[(&str, &str)] = &[
    (
        "minecraft:angler_pottery_shard",
        "minecraft:angler_pottery_sherd",
    ),
    (
        "minecraft:archer_pottery_shard",
        "minecraft:archer_pottery_sherd",
    ),
    (
        "minecraft:arms_up_pottery_shard",
        "minecraft:arms_up_pottery_sherd",
    ),
    (
        "minecraft:blade_pottery_shard",
        "minecraft:blade_pottery_sherd",
    ),
    (
        "minecraft:brewer_pottery_shard",
        "minecraft:brewer_pottery_sherd",
    ),
    (
        "minecraft:burn_pottery_shard",
        "minecraft:burn_pottery_sherd",
    ),
    (
        "minecraft:danger_pottery_shard",
        "minecraft:danger_pottery_sherd",
    ),
    (
        "minecraft:explorer_pottery_shard",
        "minecraft:explorer_pottery_sherd",
    ),
    (
        "minecraft:friend_pottery_shard",
        "minecraft:friend_pottery_sherd",
    ),
    (
        "minecraft:heart_pottery_shard",
        "minecraft:heart_pottery_sherd",
    ),
    (
        "minecraft:heartbreak_pottery_shard",
        "minecraft:heartbreak_pottery_sherd",
    ),
    (
        "minecraft:howl_pottery_shard",
        "minecraft:howl_pottery_sherd",
    ),
    (
        "minecraft:miner_pottery_shard",
        "minecraft:miner_pottery_sherd",
    ),
    (
        "minecraft:mourner_pottery_shard",
        "minecraft:mourner_pottery_sherd",
    ),
    (
        "minecraft:plenty_pottery_shard",
        "minecraft:plenty_pottery_sherd",
    ),
    (
        "minecraft:prize_pottery_shard",
        "minecraft:prize_pottery_sherd",
    ),
    (
        "minecraft:sheaf_pottery_shard",
        "minecraft:sheaf_pottery_sherd",
    ),
    (
        "minecraft:shelter_pottery_shard",
        "minecraft:shelter_pottery_sherd",
    ),
    (
        "minecraft:skull_pottery_shard",
        "minecraft:skull_pottery_sherd",
    ),
    (
        "minecraft:snort_pottery_shard",
        "minecraft:snort_pottery_sherd",
    ),
];
pub(super) const WALLS: &[&str] = &[
    "minecraft:andesite_wall",
    "minecraft:brick_wall",
    "minecraft:cobblestone_wall",
    "minecraft:diorite_wall",
    "minecraft:end_stone_brick_wall",
    "minecraft:granite_wall",
    "minecraft:mossy_cobblestone_wall",
    "minecraft:mossy_stone_brick_wall",
    "minecraft:nether_brick_wall",
    "minecraft:prismarine_wall",
    "minecraft:red_nether_brick_wall",
    "minecraft:red_sandstone_wall",
    "minecraft:sandstone_wall",
    "minecraft:stone_brick_wall",
];
pub(super) const EARLY_TERRAIN: &[&str] = &[
    "minecraft:air",
    "minecraft:basalt",
    "minecraft:bedrock",
    "minecraft:blackstone",
    "minecraft:calcite",
    "minecraft:cave_air",
    "minecraft:coarse_dirt",
    "minecraft:crimson_nylium",
    "minecraft:dirt",
    "minecraft:end_stone",
    "minecraft:grass_block",
    "minecraft:gravel",
    "minecraft:ice",
    "minecraft:lava",
    "minecraft:mycelium",
    "minecraft:nether_wart_block",
    "minecraft:netherrack",
    "minecraft:orange_terracotta",
    "minecraft:packed_ice",
    "minecraft:podzol",
    "minecraft:powder_snow",
    "minecraft:red_sand",
    "minecraft:red_sandstone",
    "minecraft:sand",
    "minecraft:sandstone",
    "minecraft:snow_block",
    "minecraft:soul_sand",
    "minecraft:soul_soil",
    "minecraft:stone",
    "minecraft:terracotta",
    "minecraft:warped_nylium",
    "minecraft:warped_wart_block",
    "minecraft:water",
    "minecraft:white_terracotta",
];
pub(super) fn legacy_biome(id: i32) -> &'static str {
    match id {
        0 => "minecraft:ocean",
        1 => "minecraft:plains",
        2 => "minecraft:desert",
        3 => "minecraft:mountains",
        4 => "minecraft:forest",
        5 => "minecraft:taiga",
        6 => "minecraft:swamp",
        7 => "minecraft:river",
        8 => "minecraft:nether_wastes",
        9 => "minecraft:the_end",
        10 => "minecraft:frozen_ocean",
        11 => "minecraft:frozen_river",
        12 => "minecraft:snowy_tundra",
        13 => "minecraft:snowy_mountains",
        14 => "minecraft:mushroom_fields",
        15 => "minecraft:mushroom_field_shore",
        16 => "minecraft:beach",
        17 => "minecraft:desert_hills",
        18 => "minecraft:wooded_hills",
        19 => "minecraft:taiga_hills",
        20 => "minecraft:mountain_edge",
        21 => "minecraft:jungle",
        22 => "minecraft:jungle_hills",
        23 => "minecraft:jungle_edge",
        24 => "minecraft:deep_ocean",
        25 => "minecraft:stone_shore",
        26 => "minecraft:snowy_beach",
        27 => "minecraft:birch_forest",
        28 => "minecraft:birch_forest_hills",
        29 => "minecraft:dark_forest",
        30 => "minecraft:snowy_taiga",
        31 => "minecraft:snowy_taiga_hills",
        32 => "minecraft:giant_tree_taiga",
        33 => "minecraft:giant_tree_taiga_hills",
        34 => "minecraft:wooded_mountains",
        35 => "minecraft:savanna",
        36 => "minecraft:savanna_plateau",
        37 => "minecraft:badlands",
        38 => "minecraft:wooded_badlands_plateau",
        39 => "minecraft:badlands_plateau",
        40 => "minecraft:small_end_islands",
        41 => "minecraft:end_midlands",
        42 => "minecraft:end_highlands",
        43 => "minecraft:end_barrens",
        44 => "minecraft:warm_ocean",
        45 => "minecraft:lukewarm_ocean",
        46 => "minecraft:cold_ocean",
        47 => "minecraft:deep_warm_ocean",
        48 => "minecraft:deep_lukewarm_ocean",
        49 => "minecraft:deep_cold_ocean",
        50 => "minecraft:deep_frozen_ocean",
        127 => "minecraft:the_void",
        129 => "minecraft:sunflower_plains",
        130 => "minecraft:desert_lakes",
        131 => "minecraft:gravelly_mountains",
        132 => "minecraft:flower_forest",
        133 => "minecraft:taiga_mountains",
        134 => "minecraft:swamp_hills",
        140 => "minecraft:ice_spikes",
        149 => "minecraft:modified_jungle",
        151 => "minecraft:modified_jungle_edge",
        155 => "minecraft:tall_birch_forest",
        156 => "minecraft:tall_birch_hills",
        157 => "minecraft:dark_forest_hills",
        158 => "minecraft:snowy_taiga_mountains",
        160 => "minecraft:giant_spruce_taiga",
        161 => "minecraft:giant_spruce_taiga_hills",
        162 => "minecraft:modified_gravelly_mountains",
        163 => "minecraft:shattered_savanna",
        164 => "minecraft:shattered_savanna_plateau",
        165 => "minecraft:eroded_badlands",
        166 => "minecraft:modified_wooded_badlands_plateau",
        167 => "minecraft:modified_badlands_plateau",
        168 => "minecraft:bamboo_jungle",
        169 => "minecraft:bamboo_jungle_hills",
        170 => "minecraft:soul_sand_valley",
        171 => "minecraft:crimson_forest",
        172 => "minecraft:warped_forest",
        173 => "minecraft:basalt_deltas",
        174 => "minecraft:dripstone_caves",
        175 => "minecraft:lush_caves",
        177 => "minecraft:meadow",
        178 => "minecraft:grove",
        179 => "minecraft:snowy_slopes",
        180 => "minecraft:snowcapped_peaks",
        181 => "minecraft:lofty_peaks",
        182 => "minecraft:stony_peaks",
        _ => "minecraft:plains",
    }
}
pub(super) const ABSTRACT_HORSES: &[&str] = &[
    "minecraft:donkey",
    "minecraft:horse",
    "minecraft:llama",
    "minecraft:mule",
    "minecraft:skeleton_horse",
    "minecraft:trader_llama",
    "minecraft:zombie_horse",
];
pub(super) const TAMEABLE_ANIMALS: &[&str] =
    &["minecraft:cat", "minecraft:parrot", "minecraft:wolf"];
pub(super) const ANIMALS: &[&str] = &[
    "minecraft:bee",
    "minecraft:chicken",
    "minecraft:cow",
    "minecraft:fox",
    "minecraft:mooshroom",
    "minecraft:ocelot",
    "minecraft:panda",
    "minecraft:pig",
    "minecraft:polar_bear",
    "minecraft:rabbit",
    "minecraft:sheep",
    "minecraft:turtle",
    "minecraft:hoglin",
];
pub(super) const MOBS: &[&str] = &[
    "minecraft:bat",
    "minecraft:blaze",
    "minecraft:cave_spider",
    "minecraft:cod",
    "minecraft:creeper",
    "minecraft:dolphin",
    "minecraft:drowned",
    "minecraft:elder_guardian",
    "minecraft:ender_dragon",
    "minecraft:enderman",
    "minecraft:endermite",
    "minecraft:evoker",
    "minecraft:ghast",
    "minecraft:giant",
    "minecraft:guardian",
    "minecraft:husk",
    "minecraft:illusioner",
    "minecraft:magma_cube",
    "minecraft:pufferfish",
    "minecraft:zombified_piglin",
    "minecraft:salmon",
    "minecraft:shulker",
    "minecraft:silverfish",
    "minecraft:skeleton",
    "minecraft:slime",
    "minecraft:snow_golem",
    "minecraft:spider",
    "minecraft:squid",
    "minecraft:stray",
    "minecraft:tropical_fish",
    "minecraft:vex",
    "minecraft:villager",
    "minecraft:iron_golem",
    "minecraft:vindicator",
    "minecraft:pillager",
    "minecraft:wandering_trader",
    "minecraft:witch",
    "minecraft:wither",
    "minecraft:wither_skeleton",
    "minecraft:zombie",
    "minecraft:zombie_villager",
    "minecraft:phantom",
    "minecraft:ravager",
    "minecraft:piglin",
];
pub(super) const LIVING_ENTITIES: &[&str] = &["minecraft:armor_stand"];
pub(super) const PROJECTILES: &[&str] = &[
    "minecraft:arrow",
    "minecraft:dragon_fireball",
    "minecraft:firework_rocket",
    "minecraft:fireball",
    "minecraft:llama_spit",
    "minecraft:small_fireball",
    "minecraft:snowball",
    "minecraft:spectral_arrow",
    "minecraft:egg",
    "minecraft:ender_pearl",
    "minecraft:experience_bottle",
    "minecraft:potion",
    "minecraft:trident",
    "minecraft:wither_skull",
];
pub(super) const SPAWN_EGGS: &[(&str, &str)] = &[
    ("minecraft:bat", "minecraft:bat_spawn_egg"),
    ("minecraft:blaze", "minecraft:blaze_spawn_egg"),
    ("minecraft:cave_spider", "minecraft:cave_spider_spawn_egg"),
    ("minecraft:chicken", "minecraft:chicken_spawn_egg"),
    ("minecraft:cow", "minecraft:cow_spawn_egg"),
    ("minecraft:creeper", "minecraft:creeper_spawn_egg"),
    ("minecraft:donkey", "minecraft:donkey_spawn_egg"),
    (
        "minecraft:elder_guardian",
        "minecraft:elder_guardian_spawn_egg",
    ),
    ("minecraft:ender_dragon", "minecraft:ender_dragon_spawn_egg"),
    ("minecraft:enderman", "minecraft:enderman_spawn_egg"),
    ("minecraft:endermite", "minecraft:endermite_spawn_egg"),
    (
        "minecraft:evocation_illager",
        "minecraft:evocation_illager_spawn_egg",
    ),
    ("minecraft:ghast", "minecraft:ghast_spawn_egg"),
    ("minecraft:guardian", "minecraft:guardian_spawn_egg"),
    ("minecraft:horse", "minecraft:horse_spawn_egg"),
    ("minecraft:husk", "minecraft:husk_spawn_egg"),
    ("minecraft:iron_golem", "minecraft:iron_golem_spawn_egg"),
    ("minecraft:llama", "minecraft:llama_spawn_egg"),
    ("minecraft:magma_cube", "minecraft:magma_cube_spawn_egg"),
    ("minecraft:mooshroom", "minecraft:mooshroom_spawn_egg"),
    ("minecraft:mule", "minecraft:mule_spawn_egg"),
    ("minecraft:ocelot", "minecraft:ocelot_spawn_egg"),
    ("minecraft:pufferfish", "minecraft:pufferfish_spawn_egg"),
    ("minecraft:parrot", "minecraft:parrot_spawn_egg"),
    ("minecraft:pig", "minecraft:pig_spawn_egg"),
    ("minecraft:polar_bear", "minecraft:polar_bear_spawn_egg"),
    ("minecraft:rabbit", "minecraft:rabbit_spawn_egg"),
    ("minecraft:sheep", "minecraft:sheep_spawn_egg"),
    ("minecraft:shulker", "minecraft:shulker_spawn_egg"),
    ("minecraft:silverfish", "minecraft:silverfish_spawn_egg"),
    ("minecraft:skeleton", "minecraft:skeleton_spawn_egg"),
    (
        "minecraft:skeleton_horse",
        "minecraft:skeleton_horse_spawn_egg",
    ),
    ("minecraft:slime", "minecraft:slime_spawn_egg"),
    ("minecraft:snow_golem", "minecraft:snow_golem_spawn_egg"),
    ("minecraft:spider", "minecraft:spider_spawn_egg"),
    ("minecraft:squid", "minecraft:squid_spawn_egg"),
    ("minecraft:stray", "minecraft:stray_spawn_egg"),
    ("minecraft:turtle", "minecraft:turtle_spawn_egg"),
    ("minecraft:vex", "minecraft:vex_spawn_egg"),
    ("minecraft:villager", "minecraft:villager_spawn_egg"),
    (
        "minecraft:vindication_illager",
        "minecraft:vindication_illager_spawn_egg",
    ),
    ("minecraft:witch", "minecraft:witch_spawn_egg"),
    ("minecraft:wither", "minecraft:wither_spawn_egg"),
    (
        "minecraft:wither_skeleton",
        "minecraft:wither_skeleton_spawn_egg",
    ),
    ("minecraft:wolf", "minecraft:wolf_spawn_egg"),
    ("minecraft:zombie", "minecraft:zombie_spawn_egg"),
    ("minecraft:zombie_horse", "minecraft:zombie_horse_spawn_egg"),
    (
        "minecraft:zombie_pigman",
        "minecraft:zombie_pigman_spawn_egg",
    ),
    (
        "minecraft:zombie_villager",
        "minecraft:zombie_villager_spawn_egg",
    ),
];

// The inherited item stack walker uses the V704 item-to-block-entity mapping.
pub(super) const ITEM_BLOCK_ENTITIES: &[(&str, &str)] = &[
    ("minecraft:furnace", "minecraft:furnace"),
    ("minecraft:lit_furnace", "minecraft:furnace"),
    ("minecraft:chest", "minecraft:chest"),
    ("minecraft:trapped_chest", "minecraft:chest"),
    ("minecraft:ender_chest", "minecraft:ender_chest"),
    ("minecraft:jukebox", "minecraft:jukebox"),
    ("minecraft:dispenser", "minecraft:dispenser"),
    ("minecraft:dropper", "minecraft:dropper"),
    ("minecraft:sign", "minecraft:sign"),
    ("minecraft:mob_spawner", "minecraft:mob_spawner"),
    ("minecraft:spawner", "minecraft:mob_spawner"),
    ("minecraft:noteblock", "minecraft:noteblock"),
    ("minecraft:brewing_stand", "minecraft:brewing_stand"),
    ("minecraft:enhanting_table", "minecraft:enchanting_table"),
    ("minecraft:command_block", "minecraft:command_block"),
    ("minecraft:beacon", "minecraft:beacon"),
    ("minecraft:skull", "minecraft:skull"),
    ("minecraft:daylight_detector", "minecraft:daylight_detector"),
    ("minecraft:hopper", "minecraft:hopper"),
    ("minecraft:banner", "minecraft:banner"),
    ("minecraft:flower_pot", "minecraft:flower_pot"),
    (
        "minecraft:repeating_command_block",
        "minecraft:command_block",
    ),
    ("minecraft:chain_command_block", "minecraft:command_block"),
    ("minecraft:shulker_box", "minecraft:shulker_box"),
    ("minecraft:white_shulker_box", "minecraft:shulker_box"),
    ("minecraft:orange_shulker_box", "minecraft:shulker_box"),
    ("minecraft:magenta_shulker_box", "minecraft:shulker_box"),
    ("minecraft:light_blue_shulker_box", "minecraft:shulker_box"),
    ("minecraft:yellow_shulker_box", "minecraft:shulker_box"),
    ("minecraft:lime_shulker_box", "minecraft:shulker_box"),
    ("minecraft:pink_shulker_box", "minecraft:shulker_box"),
    ("minecraft:gray_shulker_box", "minecraft:shulker_box"),
    ("minecraft:silver_shulker_box", "minecraft:shulker_box"),
    ("minecraft:cyan_shulker_box", "minecraft:shulker_box"),
    ("minecraft:purple_shulker_box", "minecraft:shulker_box"),
    ("minecraft:blue_shulker_box", "minecraft:shulker_box"),
    ("minecraft:brown_shulker_box", "minecraft:shulker_box"),
    ("minecraft:green_shulker_box", "minecraft:shulker_box"),
    ("minecraft:red_shulker_box", "minecraft:shulker_box"),
    ("minecraft:black_shulker_box", "minecraft:shulker_box"),
    ("minecraft:bed", "minecraft:bed"),
    ("minecraft:light_gray_shulker_box", "minecraft:shulker_box"),
    ("minecraft:white_banner", "minecraft:banner"),
    ("minecraft:orange_banner", "minecraft:banner"),
    ("minecraft:magenta_banner", "minecraft:banner"),
    ("minecraft:light_blue_banner", "minecraft:banner"),
    ("minecraft:yellow_banner", "minecraft:banner"),
    ("minecraft:lime_banner", "minecraft:banner"),
    ("minecraft:pink_banner", "minecraft:banner"),
    ("minecraft:gray_banner", "minecraft:banner"),
    ("minecraft:silver_banner", "minecraft:banner"),
    ("minecraft:cyan_banner", "minecraft:banner"),
    ("minecraft:purple_banner", "minecraft:banner"),
    ("minecraft:blue_banner", "minecraft:banner"),
    ("minecraft:brown_banner", "minecraft:banner"),
    ("minecraft:green_banner", "minecraft:banner"),
    ("minecraft:red_banner", "minecraft:banner"),
    ("minecraft:black_banner", "minecraft:banner"),
    ("minecraft:standing_sign", "minecraft:sign"),
    ("minecraft:wall_sign", "minecraft:sign"),
    ("minecraft:piston_head", "minecraft:piston"),
    (
        "minecraft:daylight_detector_inverted",
        "minecraft:daylight_detector",
    ),
    ("minecraft:unpowered_comparator", "minecraft:comparator"),
    ("minecraft:powered_comparator", "minecraft:comparator"),
    ("minecraft:wall_banner", "minecraft:banner"),
    ("minecraft:standing_banner", "minecraft:banner"),
    ("minecraft:structure_block", "minecraft:structure_block"),
    ("minecraft:end_portal", "minecraft:end_portal"),
    ("minecraft:end_gateway", "minecraft:end_gateway"),
    ("minecraft:shield", "minecraft:banner"),
    ("minecraft:white_bed", "minecraft:bed"),
    ("minecraft:orange_bed", "minecraft:bed"),
    ("minecraft:magenta_bed", "minecraft:bed"),
    ("minecraft:light_blue_bed", "minecraft:bed"),
    ("minecraft:yellow_bed", "minecraft:bed"),
    ("minecraft:lime_bed", "minecraft:bed"),
    ("minecraft:pink_bed", "minecraft:bed"),
    ("minecraft:gray_bed", "minecraft:bed"),
    ("minecraft:silver_bed", "minecraft:bed"),
    ("minecraft:cyan_bed", "minecraft:bed"),
    ("minecraft:purple_bed", "minecraft:bed"),
    ("minecraft:blue_bed", "minecraft:bed"),
    ("minecraft:brown_bed", "minecraft:bed"),
    ("minecraft:green_bed", "minecraft:bed"),
    ("minecraft:red_bed", "minecraft:bed"),
    ("minecraft:black_bed", "minecraft:bed"),
    ("minecraft:oak_sign", "minecraft:sign"),
    ("minecraft:spruce_sign", "minecraft:sign"),
    ("minecraft:birch_sign", "minecraft:sign"),
    ("minecraft:jungle_sign", "minecraft:sign"),
    ("minecraft:acacia_sign", "minecraft:sign"),
    ("minecraft:dark_oak_sign", "minecraft:sign"),
    ("minecraft:crimson_sign", "minecraft:sign"),
    ("minecraft:warped_sign", "minecraft:sign"),
    ("minecraft:skeleton_skull", "minecraft:skull"),
    ("minecraft:wither_skeleton_skull", "minecraft:skull"),
    ("minecraft:zombie_head", "minecraft:skull"),
    ("minecraft:player_head", "minecraft:skull"),
    ("minecraft:creeper_head", "minecraft:skull"),
    ("minecraft:dragon_head", "minecraft:skull"),
    ("minecraft:barrel", "minecraft:barrel"),
    ("minecraft:conduit", "minecraft:conduit"),
    ("minecraft:smoker", "minecraft:smoker"),
    ("minecraft:blast_furnace", "minecraft:blast_furnace"),
    ("minecraft:lectern", "minecraft:lectern"),
    ("minecraft:bell", "minecraft:bell"),
    ("minecraft:jigsaw", "minecraft:jigsaw"),
    ("minecraft:campfire", "minecraft:campfire"),
    ("minecraft:bee_nest", "minecraft:beehive"),
    ("minecraft:beehive", "minecraft:beehive"),
    ("minecraft:sculk_sensor", "minecraft:sculk_sensor"),
    ("minecraft:decorated_pot", "minecraft:decorated_pot"),
    ("minecraft:crafter", "minecraft:crafter"),
    ("minecraft:enchanting_table", "minecraft:enchanting_table"),
    ("minecraft:comparator", "minecraft:comparator"),
    ("minecraft:light_gray_bed", "minecraft:bed"),
    ("minecraft:light_gray_banner", "minecraft:banner"),
    ("minecraft:soul_campfire", "minecraft:campfire"),
    ("minecraft:sculk_catalyst", "minecraft:sculk_catalyst"),
    ("minecraft:mangrove_sign", "minecraft:sign"),
    ("minecraft:sculk_shrieker", "minecraft:sculk_shrieker"),
    (
        "minecraft:chiseled_bookshelf",
        "minecraft:chiseled_bookshelf",
    ),
    ("minecraft:bamboo_sign", "minecraft:sign"),
    ("minecraft:oak_hanging_sign", "minecraft:sign"),
    ("minecraft:spruce_hanging_sign", "minecraft:sign"),
    ("minecraft:birch_hanging_sign", "minecraft:sign"),
    ("minecraft:jungle_hanging_sign", "minecraft:sign"),
    ("minecraft:acacia_hanging_sign", "minecraft:sign"),
    ("minecraft:dark_oak_hanging_sign", "minecraft:sign"),
    ("minecraft:mangrove_hanging_sign", "minecraft:sign"),
    ("minecraft:bamboo_hanging_sign", "minecraft:sign"),
    ("minecraft:crimson_hanging_sign", "minecraft:sign"),
    ("minecraft:warped_hanging_sign", "minecraft:sign"),
    ("minecraft:piglin_head", "minecraft:skull"),
    ("minecraft:suspicious_sand", "minecraft:brushable_block"),
    ("minecraft:cherry_sign", "minecraft:sign"),
    ("minecraft:cherry_hanging_sign", "minecraft:sign"),
    ("minecraft:suspicious_gravel", "minecraft:brushable_block"),
    (
        "minecraft:calibrated_sculk_sensor",
        "minecraft:calibrated_sculk_sensor",
    ),
    ("minecraft:trial_spawner", "minecraft:trial_spawner"),
    ("minecraft:vault", "minecraft:vault"),
];

// V704 mappings in the 1.15-and-later schema.
pub(super) const ITEM_ENTITIES: &[(&str, &str)] = &[
    ("minecraft:armor_stand", "minecraft:armor_stand"),
    ("minecraft:painting", "minecraft:painting"),
    ("minecraft:boat", "minecraft:boat"),
    ("minecraft:oak_boat", "minecraft:boat"),
    ("minecraft:oak_chest_boat", "minecraft:chest_boat"),
    ("minecraft:spruce_boat", "minecraft:boat"),
    ("minecraft:spruce_chest_boat", "minecraft:chest_boat"),
    ("minecraft:birch_boat", "minecraft:boat"),
    ("minecraft:birch_chest_boat", "minecraft:chest_boat"),
    ("minecraft:jungle_boat", "minecraft:boat"),
    ("minecraft:jungle_chest_boat", "minecraft:chest_boat"),
    ("minecraft:acacia_boat", "minecraft:boat"),
    ("minecraft:acacia_chest_boat", "minecraft:chest_boat"),
    ("minecraft:cherry_boat", "minecraft:boat"),
    ("minecraft:cherry_chest_boat", "minecraft:chest_boat"),
    ("minecraft:dark_oak_boat", "minecraft:boat"),
    ("minecraft:dark_oak_chest_boat", "minecraft:chest_boat"),
    ("minecraft:mangrove_boat", "minecraft:boat"),
    ("minecraft:mangrove_chest_boat", "minecraft:chest_boat"),
    ("minecraft:bamboo_raft", "minecraft:boat"),
    ("minecraft:bamboo_chest_raft", "minecraft:chest_boat"),
    ("minecraft:minecart", "minecraft:minecart"),
    ("minecraft:chest_minecart", "minecraft:chest_minecart"),
    ("minecraft:furnace_minecart", "minecraft:furnace_minecart"),
    ("minecraft:tnt_minecart", "minecraft:tnt_minecart"),
    ("minecraft:hopper_minecart", "minecraft:hopper_minecart"),
    ("minecraft:item_frame", "minecraft:item_frame"),
    ("minecraft:glow_item_frame", "minecraft:glow_item_frame"),
    ("minecraft:pufferfish_bucket", "minecraft:pufferfish"),
    ("minecraft:salmon_bucket", "minecraft:salmon"),
    ("minecraft:cod_bucket", "minecraft:cod"),
    ("minecraft:tropical_fish_bucket", "minecraft:tropical_fish"),
    ("minecraft:axolotl_bucket", "minecraft:axolotl"),
    ("minecraft:tadpole_bucket", "minecraft:tadpole"),
];

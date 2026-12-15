//! Item-to-tag ID tables used by V99, V704, and V705.

pub(super) fn v99_block_entity(item: &str) -> Option<&'static str> {
    match item {
        "minecraft:furnace" | "minecraft:lit_furnace" => Some("Furnace"),
        "minecraft:chest" | "minecraft:trapped_chest" => Some("Chest"),
        "minecraft:ender_chest" => Some("EnderChest"),
        "minecraft:jukebox" => Some("RecordPlayer"),
        "minecraft:dispenser" => Some("Trap"),
        "minecraft:dropper" => Some("Dropper"),
        "minecraft:sign" | "minecraft:standing_sign" | "minecraft:wall_sign" => Some("Sign"),
        "minecraft:mob_spawner" => Some("MobSpawner"),
        "minecraft:noteblock" => Some("Music"),
        "minecraft:brewing_stand" => Some("Cauldron"),
        "minecraft:enhanting_table" => Some("EnchantTable"),
        "minecraft:command_block"
        | "minecraft:repeating_command_block"
        | "minecraft:chain_command_block" => Some("CommandBlock"),
        "minecraft:beacon" => Some("Beacon"),
        "minecraft:skull" => Some("Skull"),
        "minecraft:daylight_detector" | "minecraft:daylight_detector_inverted" => {
            Some("DLDetector")
        }
        "minecraft:hopper" => Some("Hopper"),
        "minecraft:banner"
        | "minecraft:wall_banner"
        | "minecraft:standing_banner"
        | "minecraft:shield" => Some("Banner"),
        "minecraft:flower_pot" => Some("FlowerPot"),
        "minecraft:piston_head" => Some("Piston"),
        "minecraft:unpowered_comparator" | "minecraft:powered_comparator" => Some("Comparator"),
        "minecraft:structure_block" => Some("Structure"),
        "minecraft:end_portal" => Some("Airportal"),
        "minecraft:end_gateway" => Some("EndGateway"),
        _ => None,
    }
}

pub(super) fn v99_entity(item: &str) -> Option<&'static str> {
    match item {
        "minecraft:armor_stand" => Some("ArmorStand"),
        "minecraft:painting" => Some("Painting"),
        _ => None,
    }
}

pub(super) fn v704_block_entity(item: &str) -> Option<&'static str> {
    match item {
        "minecraft:furnace" | "minecraft:lit_furnace" => Some("minecraft:furnace"),
        "minecraft:chest" | "minecraft:trapped_chest" => Some("minecraft:chest"),
        "minecraft:ender_chest" => Some("minecraft:ender_chest"),
        "minecraft:jukebox" => Some("minecraft:jukebox"),
        "minecraft:dispenser" => Some("minecraft:dispenser"),
        "minecraft:dropper" => Some("minecraft:dropper"),
        "minecraft:sign"
        | "minecraft:standing_sign"
        | "minecraft:wall_sign"
        | "minecraft:oak_sign"
        | "minecraft:spruce_sign"
        | "minecraft:birch_sign"
        | "minecraft:jungle_sign"
        | "minecraft:acacia_sign"
        | "minecraft:dark_oak_sign"
        | "minecraft:crimson_sign"
        | "minecraft:warped_sign" => Some("minecraft:sign"),
        "minecraft:mob_spawner" | "minecraft:spawner" => Some("minecraft:mob_spawner"),
        "minecraft:noteblock" => Some("minecraft:noteblock"),
        "minecraft:brewing_stand" => Some("minecraft:brewing_stand"),
        "minecraft:enhanting_table" => Some("minecraft:enchanting_table"),
        "minecraft:command_block"
        | "minecraft:repeating_command_block"
        | "minecraft:chain_command_block" => Some("minecraft:command_block"),
        "minecraft:beacon" => Some("minecraft:beacon"),
        "minecraft:skull"
        | "minecraft:skeleton_skull"
        | "minecraft:wither_skeleton_skull"
        | "minecraft:zombie_head"
        | "minecraft:player_head"
        | "minecraft:creeper_head"
        | "minecraft:dragon_head" => Some("minecraft:skull"),
        "minecraft:daylight_detector" | "minecraft:daylight_detector_inverted" => {
            Some("minecraft:daylight_detector")
        }
        "minecraft:hopper" => Some("minecraft:hopper"),
        "minecraft:banner"
        | "minecraft:white_banner"
        | "minecraft:orange_banner"
        | "minecraft:magenta_banner"
        | "minecraft:light_blue_banner"
        | "minecraft:yellow_banner"
        | "minecraft:lime_banner"
        | "minecraft:pink_banner"
        | "minecraft:gray_banner"
        | "minecraft:silver_banner"
        | "minecraft:light_gray_banner"
        | "minecraft:cyan_banner"
        | "minecraft:purple_banner"
        | "minecraft:blue_banner"
        | "minecraft:brown_banner"
        | "minecraft:green_banner"
        | "minecraft:red_banner"
        | "minecraft:black_banner"
        | "minecraft:wall_banner"
        | "minecraft:standing_banner"
        | "minecraft:shield" => Some("minecraft:banner"),
        "minecraft:flower_pot" => Some("minecraft:flower_pot"),
        "minecraft:shulker_box"
        | "minecraft:white_shulker_box"
        | "minecraft:orange_shulker_box"
        | "minecraft:magenta_shulker_box"
        | "minecraft:light_blue_shulker_box"
        | "minecraft:yellow_shulker_box"
        | "minecraft:lime_shulker_box"
        | "minecraft:pink_shulker_box"
        | "minecraft:gray_shulker_box"
        | "minecraft:silver_shulker_box"
        | "minecraft:cyan_shulker_box"
        | "minecraft:purple_shulker_box"
        | "minecraft:blue_shulker_box"
        | "minecraft:brown_shulker_box"
        | "minecraft:green_shulker_box"
        | "minecraft:red_shulker_box"
        | "minecraft:black_shulker_box"
        | "minecraft:light_gray_shulker_box" => Some("minecraft:shulker_box"),
        "minecraft:bed"
        | "minecraft:white_bed"
        | "minecraft:orange_bed"
        | "minecraft:magenta_bed"
        | "minecraft:light_blue_bed"
        | "minecraft:yellow_bed"
        | "minecraft:lime_bed"
        | "minecraft:pink_bed"
        | "minecraft:gray_bed"
        | "minecraft:silver_bed"
        | "minecraft:light_gray_bed"
        | "minecraft:cyan_bed"
        | "minecraft:purple_bed"
        | "minecraft:blue_bed"
        | "minecraft:brown_bed"
        | "minecraft:green_bed"
        | "minecraft:red_bed"
        | "minecraft:black_bed" => Some("minecraft:bed"),
        "minecraft:piston_head" => Some("minecraft:piston"),
        "minecraft:unpowered_comparator" | "minecraft:powered_comparator" => {
            Some("minecraft:comparator")
        }
        "minecraft:structure_block" => Some("minecraft:structure_block"),
        "minecraft:end_portal" => Some("minecraft:end_portal"),
        "minecraft:end_gateway" => Some("minecraft:end_gateway"),
        "minecraft:barrel" => Some("minecraft:barrel"),
        "minecraft:conduit" => Some("minecraft:conduit"),
        "minecraft:smoker" => Some("minecraft:smoker"),
        "minecraft:blast_furnace" => Some("minecraft:blast_furnace"),
        "minecraft:lectern" => Some("minecraft:lectern"),
        "minecraft:bell" => Some("minecraft:bell"),
        "minecraft:jigsaw" => Some("minecraft:jigsaw"),
        "minecraft:campfire" => Some("minecraft:campfire"),
        "minecraft:bee_nest" | "minecraft:beehive" => Some("minecraft:beehive"),
        "minecraft:sculk_sensor" => Some("minecraft:sculk_sensor"),
        "minecraft:decorated_pot" => Some("minecraft:decorated_pot"),
        "minecraft:crafter" => Some("minecraft:crafter"),
        _ => None,
    }
}

pub(super) fn v705_entity(item: &str) -> Option<&'static str> {
    match item {
        "minecraft:armor_stand" => Some("minecraft:armor_stand"),
        "minecraft:painting" => Some("minecraft:painting"),
        "minecraft:armadillo_spawn_egg" => Some("minecraft:armadillo"),
        "minecraft:allay_spawn_egg" => Some("minecraft:allay"),
        "minecraft:axolotl_spawn_egg" => Some("minecraft:axolotl"),
        "minecraft:bat_spawn_egg" => Some("minecraft:bat"),
        "minecraft:bee_spawn_egg" => Some("minecraft:bee"),
        "minecraft:blaze_spawn_egg" => Some("minecraft:blaze"),
        "minecraft:bogged_spawn_egg" => Some("minecraft:bogged"),
        "minecraft:breeze_spawn_egg" => Some("minecraft:breeze"),
        "minecraft:cat_spawn_egg" => Some("minecraft:cat"),
        "minecraft:camel_spawn_egg" => Some("minecraft:camel"),
        "minecraft:cave_spider_spawn_egg" => Some("minecraft:cave_spider"),
        "minecraft:chicken_spawn_egg" => Some("minecraft:chicken"),
        "minecraft:cod_spawn_egg" => Some("minecraft:cod"),
        "minecraft:cow_spawn_egg" => Some("minecraft:cow"),
        "minecraft:creeper_spawn_egg" => Some("minecraft:creeper"),
        "minecraft:dolphin_spawn_egg" => Some("minecraft:dolphin"),
        "minecraft:donkey_spawn_egg" => Some("minecraft:donkey"),
        "minecraft:drowned_spawn_egg" => Some("minecraft:drowned"),
        "minecraft:elder_guardian_spawn_egg" => Some("minecraft:elder_guardian"),
        "minecraft:ender_dragon_spawn_egg" => Some("minecraft:ender_dragon"),
        "minecraft:enderman_spawn_egg" => Some("minecraft:enderman"),
        "minecraft:endermite_spawn_egg" => Some("minecraft:endermite"),
        "minecraft:evoker_spawn_egg" => Some("minecraft:evoker"),
        "minecraft:fox_spawn_egg" => Some("minecraft:fox"),
        "minecraft:frog_spawn_egg" => Some("minecraft:frog"),
        "minecraft:ghast_spawn_egg" => Some("minecraft:ghast"),
        "minecraft:glow_squid_spawn_egg" => Some("minecraft:glow_squid"),
        "minecraft:goat_spawn_egg" => Some("minecraft:goat"),
        "minecraft:guardian_spawn_egg" => Some("minecraft:guardian"),
        "minecraft:hoglin_spawn_egg" => Some("minecraft:hoglin"),
        "minecraft:horse_spawn_egg" => Some("minecraft:horse"),
        "minecraft:husk_spawn_egg" => Some("minecraft:husk"),
        "minecraft:iron_golem_spawn_egg" => Some("minecraft:iron_golem"),
        "minecraft:llama_spawn_egg" => Some("minecraft:llama"),
        "minecraft:magma_cube_spawn_egg" => Some("minecraft:magma_cube"),
        "minecraft:mooshroom_spawn_egg" => Some("minecraft:mooshroom"),
        "minecraft:mule_spawn_egg" => Some("minecraft:mule"),
        "minecraft:ocelot_spawn_egg" => Some("minecraft:ocelot"),
        "minecraft:panda_spawn_egg" => Some("minecraft:panda"),
        "minecraft:parrot_spawn_egg" => Some("minecraft:parrot"),
        "minecraft:phantom_spawn_egg" => Some("minecraft:phantom"),
        "minecraft:pig_spawn_egg" => Some("minecraft:pig"),
        "minecraft:piglin_spawn_egg" => Some("minecraft:piglin"),
        "minecraft:piglin_brute_spawn_egg" => Some("minecraft:piglin_brute"),
        "minecraft:pillager_spawn_egg" => Some("minecraft:pillager"),
        "minecraft:polar_bear_spawn_egg" => Some("minecraft:polar_bear"),
        "minecraft:pufferfish_spawn_egg" => Some("minecraft:pufferfish"),
        "minecraft:rabbit_spawn_egg" => Some("minecraft:rabbit"),
        "minecraft:ravager_spawn_egg" => Some("minecraft:ravager"),
        "minecraft:salmon_spawn_egg" => Some("minecraft:salmon"),
        "minecraft:sheep_spawn_egg" => Some("minecraft:sheep"),
        "minecraft:shulker_spawn_egg" => Some("minecraft:shulker"),
        "minecraft:silverfish_spawn_egg" => Some("minecraft:silverfish"),
        "minecraft:skeleton_spawn_egg" => Some("minecraft:skeleton"),
        "minecraft:skeleton_horse_spawn_egg" => Some("minecraft:skeleton_horse"),
        "minecraft:slime_spawn_egg" => Some("minecraft:slime"),
        "minecraft:sniffer_spawn_egg" => Some("minecraft:sniffer"),
        "minecraft:snow_golem_spawn_egg" => Some("minecraft:snow_golem"),
        "minecraft:spider_spawn_egg" => Some("minecraft:spider"),
        "minecraft:squid_spawn_egg" => Some("minecraft:squid"),
        "minecraft:stray_spawn_egg" => Some("minecraft:stray"),
        "minecraft:strider_spawn_egg" => Some("minecraft:strider"),
        "minecraft:tadpole_spawn_egg" => Some("minecraft:tadpole"),
        "minecraft:trader_llama_spawn_egg" => Some("minecraft:trader_llama"),
        "minecraft:tropical_fish_spawn_egg" => Some("minecraft:tropical_fish"),
        "minecraft:turtle_spawn_egg" => Some("minecraft:turtle"),
        "minecraft:vex_spawn_egg" => Some("minecraft:vex"),
        "minecraft:villager_spawn_egg" => Some("minecraft:villager"),
        "minecraft:vindicator_spawn_egg" => Some("minecraft:vindicator"),
        "minecraft:wandering_trader_spawn_egg" => Some("minecraft:wandering_trader"),
        "minecraft:warden_spawn_egg" => Some("minecraft:warden"),
        "minecraft:witch_spawn_egg" => Some("minecraft:witch"),
        "minecraft:wither_spawn_egg" => Some("minecraft:wither"),
        "minecraft:wither_skeleton_spawn_egg" => Some("minecraft:wither_skeleton"),
        "minecraft:wolf_spawn_egg" => Some("minecraft:wolf"),
        "minecraft:zoglin_spawn_egg" => Some("minecraft:zoglin"),
        "minecraft:zombie_spawn_egg" => Some("minecraft:zombie"),
        "minecraft:zombie_horse_spawn_egg" => Some("minecraft:zombie_horse"),
        "minecraft:zombie_villager_spawn_egg" => Some("minecraft:zombie_villager"),
        "minecraft:zombified_piglin_spawn_egg" => Some("minecraft:zombified_piglin"),
        "minecraft:item_frame" => Some("minecraft:item_frame"),
        "minecraft:boat" | "minecraft:oak_boat" => Some("minecraft:oak_boat"),
        "minecraft:oak_chest_boat" => Some("minecraft:oak_chest_boat"),
        "minecraft:spruce_boat" => Some("minecraft:spruce_boat"),
        "minecraft:spruce_chest_boat" => Some("minecraft:spruce_chest_boat"),
        "minecraft:birch_boat" => Some("minecraft:birch_boat"),
        "minecraft:birch_chest_boat" => Some("minecraft:birch_chest_boat"),
        "minecraft:jungle_boat" => Some("minecraft:jungle_boat"),
        "minecraft:jungle_chest_boat" => Some("minecraft:jungle_chest_boat"),
        "minecraft:acacia_boat" => Some("minecraft:acacia_boat"),
        "minecraft:acacia_chest_boat" => Some("minecraft:acacia_chest_boat"),
        "minecraft:cherry_boat" => Some("minecraft:cherry_boat"),
        "minecraft:cherry_chest_boat" => Some("minecraft:cherry_chest_boat"),
        "minecraft:dark_oak_boat" => Some("minecraft:dark_oak_boat"),
        "minecraft:dark_oak_chest_boat" => Some("minecraft:dark_oak_chest_boat"),
        "minecraft:mangrove_boat" => Some("minecraft:mangrove_boat"),
        "minecraft:mangrove_chest_boat" => Some("minecraft:mangrove_chest_boat"),
        "minecraft:bamboo_raft" => Some("minecraft:bamboo_raft"),
        "minecraft:bamboo_chest_raft" => Some("minecraft:bamboo_chest_raft"),
        "minecraft:minecart" => Some("minecraft:minecart"),
        "minecraft:chest_minecart" => Some("minecraft:chest_minecart"),
        "minecraft:furnace_minecart" => Some("minecraft:furnace_minecart"),
        "minecraft:tnt_minecart" => Some("minecraft:tnt_minecart"),
        "minecraft:hopper_minecart" => Some("minecraft:hopper_minecart"),
        _ => None,
    }
}

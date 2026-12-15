//! Item-bearing paths and identifier hooks of the componentization schemas.
use super::super::{Dynamic as D, nbt::namespaced};

pub(super) fn visit(tag: &mut D, item: &str, mut fix: impl FnMut(&mut D)) {
    for key in ["Items", "ChargedProjectiles"] {
        tag.update(key, |list| list.each(&mut fix));
    }
    for key in ["CanDestroy", "CanPlaceOn"] {
        tag.update(key, |list| {
            list.each(|block| {
                if let Some(name) = block.as_str() {
                    *block = D::string(namespaced(name));
                }
            })
        });
    }
    tag.update("BlockEntityTag", |block| {
        if let Some(id) = id_for(ITEM_BLOCK_ENTITIES, item) {
            block.set("id", D::string(id));
        }
        block_entity(block, &mut fix, 0);
    });
    tag.update("EntityTag", |entity| {
        if entity.get("id").is_none()
            && let Some(id) = id_for(ITEM_ENTITIES, item)
        {
            entity.set("id", D::string(id));
        }
        entity_tree(entity, &mut fix, 0);
    });
}

fn id_for(table: &[(&str, &'static str)], item: &str) -> Option<&'static str> {
    table
        .binary_search_by_key(&item, |&(id, _)| id)
        .ok()
        .map(|i| table[i].1)
}

fn unpack(value: &mut D) {
    if let Some(name) = value.as_str() {
        *value = D::compound([("id", D::string(namespaced(name))), ("count", D::Int(1))]);
    }
}

pub(super) fn unpack_component_stacks(components: &mut D) {
    for key in ["minecraft:charged_projectiles", "minecraft:bundle_contents"] {
        components.update(key, |list| list.each(unpack));
    }
    components.update("minecraft:container", |list| {
        list.each(|slot| slot.update("item", unpack))
    });
    components.update("minecraft:block_entity_data", |block| {
        block_entity(block, &mut unpack, 0)
    });
    components.update("minecraft:entity_data", |entity| {
        entity_tree(entity, &mut unpack, 0)
    });
    components.update("minecraft:bees", |bees| {
        bees.each(|bee| bee.update("entity_data", |entity| entity_tree(entity, &mut unpack, 0)))
    });
}

fn entity_tree(tag: &mut D, fix: &mut impl FnMut(&mut D), depth: usize) {
    if depth >= 256 {
        return;
    }
    tag.update("Passengers", |list| {
        list.each(|entity| entity_tree(entity, fix, depth + 1))
    });
    for key in ["ArmorItems", "HandItems"] {
        tag.update(key, |list| list.each(&mut *fix));
    }
    tag.update("body_armor_item", &mut *fix);
    let id = tag.str("id").to_owned();
    let id = namespaced(&id);
    match id.as_ref() {
        "minecraft:item"
        | "minecraft:item_frame"
        | "minecraft:glow_item_frame"
        | "minecraft:potion" => tag.update("Item", fix),
        "minecraft:arrow"
        | "minecraft:spectral_arrow"
        | "minecraft:trident"
        | "minecraft:item_display" => tag.update("item", fix),
        "minecraft:firework_rocket" => tag.update("FireworksItem", fix),
        "minecraft:horse" | "minecraft:skeleton_horse" | "minecraft:zombie_horse" => {
            tag.update("SaddleItem", fix)
        }
        "minecraft:donkey" | "minecraft:mule" | "minecraft:llama" | "minecraft:trader_llama" => {
            tag.update("SaddleItem", &mut *fix);
            tag.update("Items", |list| list.each(fix));
        }
        "minecraft:chest_boat" | "minecraft:chest_minecart" | "minecraft:hopper_minecart" => {
            tag.update("Items", |list| list.each(fix))
        }
        "minecraft:villager"
        | "minecraft:wandering_trader"
        | "minecraft:piglin"
        | "minecraft:pillager"
        | "minecraft:allay" => {
            tag.update("Inventory", |list| list.each(&mut *fix));
            if matches!(
                id.as_ref(),
                "minecraft:villager" | "minecraft:wandering_trader"
            ) {
                tag.update("Offers", |offers| {
                    offers.update("Recipes", |list| {
                        list.each(|trade| {
                            for key in ["buy", "buyB", "sell"] {
                                trade.update(key, &mut *fix);
                            }
                        })
                    })
                });
            }
        }
        "minecraft:falling_block" => tag.update("TileEntityData", |block| {
            block_entity(block, fix, depth + 1)
        }),
        "minecraft:spawner_minecart" => spawner(tag, fix, depth),
        "minecraft:area_effect_cloud" => {
            tag.update("Particle", |particle| particle.update("item", fix))
        }
        _ => {}
    }
}

fn spawner(tag: &mut D, fix: &mut impl FnMut(&mut D), depth: usize) {
    tag.update("SpawnData", |spawn| {
        spawn.update("entity", |entity| entity_tree(entity, fix, depth + 1))
    });
    tag.update("SpawnPotentials", |list| {
        list.each(|potential| {
            potential.update("data", |spawn| {
                spawn.update("entity", |entity| entity_tree(entity, fix, depth + 1));
            })
        })
    });
}

fn block_entity(tag: &mut D, fix: &mut impl FnMut(&mut D), depth: usize) {
    if depth >= 256 {
        return;
    }
    let id = tag.str("id").to_owned();
    match namespaced(&id).as_ref() {
        "minecraft:chest"
        | "minecraft:trapped_chest"
        | "minecraft:furnace"
        | "minecraft:smoker"
        | "minecraft:blast_furnace"
        | "minecraft:dispenser"
        | "minecraft:dropper"
        | "minecraft:hopper"
        | "minecraft:brewing_stand"
        | "minecraft:barrel"
        | "minecraft:shulker_box"
        | "minecraft:campfire"
        | "minecraft:chiseled_bookshelf"
        | "minecraft:crafter" => tag.update("Items", |list| list.each(fix)),
        "minecraft:jukebox" => tag.update("RecordItem", fix),
        "minecraft:lectern" => tag.update("Book", fix),
        "minecraft:decorated_pot" | "minecraft:suspicious_sand" | "minecraft:brushable_block" => {
            tag.update("item", fix)
        }
        "minecraft:beehive" => tag.update("bees", |list| {
            list.each(|bee| {
                bee.update("entity_data", |entity| entity_tree(entity, fix, depth + 1));
            })
        }),
        "minecraft:mob_spawner" | "minecraft:spawner" => spawner(tag, fix, depth),
        "minecraft:trial_spawner" => {
            tag.update("spawn_data", |spawn| {
                spawn.update("entity", |entity| entity_tree(entity, fix, depth + 1))
            });
        }
        "minecraft:vault" => {
            tag.update("config", |config| config.update("key_item", &mut *fix));
            tag.update("server_data", |data| {
                data.update("items_to_eject", |list| list.each(&mut *fix))
            });
            tag.update("shared_data", |data| data.update("display_item", fix));
        }
        _ => {}
    }
}

const ITEM_ENTITIES: &[(&str, &str)] = &[
    ("minecraft:acacia_boat", "minecraft:acacia_boat"),
    ("minecraft:acacia_chest_boat", "minecraft:acacia_chest_boat"),
    ("minecraft:allay_spawn_egg", "minecraft:allay"),
    ("minecraft:armadillo_spawn_egg", "minecraft:armadillo"),
    ("minecraft:armor_stand", "minecraft:armor_stand"),
    ("minecraft:axolotl_spawn_egg", "minecraft:axolotl"),
    ("minecraft:bamboo_chest_raft", "minecraft:bamboo_chest_raft"),
    ("minecraft:bamboo_raft", "minecraft:bamboo_raft"),
    ("minecraft:bat_spawn_egg", "minecraft:bat"),
    ("minecraft:bee_spawn_egg", "minecraft:bee"),
    ("minecraft:birch_boat", "minecraft:birch_boat"),
    ("minecraft:birch_chest_boat", "minecraft:birch_chest_boat"),
    ("minecraft:blaze_spawn_egg", "minecraft:blaze"),
    ("minecraft:boat", "minecraft:oak_boat"),
    ("minecraft:bogged_spawn_egg", "minecraft:bogged"),
    ("minecraft:breeze_spawn_egg", "minecraft:breeze"),
    ("minecraft:camel_spawn_egg", "minecraft:camel"),
    ("minecraft:cat_spawn_egg", "minecraft:cat"),
    ("minecraft:cave_spider_spawn_egg", "minecraft:cave_spider"),
    ("minecraft:cherry_boat", "minecraft:cherry_boat"),
    ("minecraft:cherry_chest_boat", "minecraft:cherry_chest_boat"),
    ("minecraft:chest_minecart", "minecraft:chest_minecart"),
    ("minecraft:chicken_spawn_egg", "minecraft:chicken"),
    ("minecraft:cod_spawn_egg", "minecraft:cod"),
    ("minecraft:cow_spawn_egg", "minecraft:cow"),
    ("minecraft:creeper_spawn_egg", "minecraft:creeper"),
    ("minecraft:dark_oak_boat", "minecraft:dark_oak_boat"),
    (
        "minecraft:dark_oak_chest_boat",
        "minecraft:dark_oak_chest_boat",
    ),
    ("minecraft:dolphin_spawn_egg", "minecraft:dolphin"),
    ("minecraft:donkey_spawn_egg", "minecraft:donkey"),
    ("minecraft:drowned_spawn_egg", "minecraft:drowned"),
    (
        "minecraft:elder_guardian_spawn_egg",
        "minecraft:elder_guardian",
    ),
    ("minecraft:ender_dragon_spawn_egg", "minecraft:ender_dragon"),
    ("minecraft:enderman_spawn_egg", "minecraft:enderman"),
    ("minecraft:endermite_spawn_egg", "minecraft:endermite"),
    ("minecraft:evoker_spawn_egg", "minecraft:evoker"),
    ("minecraft:fox_spawn_egg", "minecraft:fox"),
    ("minecraft:frog_spawn_egg", "minecraft:frog"),
    ("minecraft:furnace_minecart", "minecraft:furnace_minecart"),
    ("minecraft:ghast_spawn_egg", "minecraft:ghast"),
    ("minecraft:glow_squid_spawn_egg", "minecraft:glow_squid"),
    ("minecraft:goat_spawn_egg", "minecraft:goat"),
    ("minecraft:guardian_spawn_egg", "minecraft:guardian"),
    ("minecraft:hoglin_spawn_egg", "minecraft:hoglin"),
    ("minecraft:hopper_minecart", "minecraft:hopper_minecart"),
    ("minecraft:horse_spawn_egg", "minecraft:horse"),
    ("minecraft:husk_spawn_egg", "minecraft:husk"),
    ("minecraft:iron_golem_spawn_egg", "minecraft:iron_golem"),
    ("minecraft:item_frame", "minecraft:item_frame"),
    ("minecraft:jungle_boat", "minecraft:jungle_boat"),
    ("minecraft:jungle_chest_boat", "minecraft:jungle_chest_boat"),
    ("minecraft:llama_spawn_egg", "minecraft:llama"),
    ("minecraft:magma_cube_spawn_egg", "minecraft:magma_cube"),
    ("minecraft:mangrove_boat", "minecraft:mangrove_boat"),
    (
        "minecraft:mangrove_chest_boat",
        "minecraft:mangrove_chest_boat",
    ),
    ("minecraft:minecart", "minecraft:minecart"),
    ("minecraft:mooshroom_spawn_egg", "minecraft:mooshroom"),
    ("minecraft:mule_spawn_egg", "minecraft:mule"),
    ("minecraft:oak_boat", "minecraft:oak_boat"),
    ("minecraft:oak_chest_boat", "minecraft:oak_chest_boat"),
    ("minecraft:ocelot_spawn_egg", "minecraft:ocelot"),
    ("minecraft:painting", "minecraft:painting"),
    ("minecraft:panda_spawn_egg", "minecraft:panda"),
    ("minecraft:parrot_spawn_egg", "minecraft:parrot"),
    ("minecraft:phantom_spawn_egg", "minecraft:phantom"),
    ("minecraft:pig_spawn_egg", "minecraft:pig"),
    ("minecraft:piglin_brute_spawn_egg", "minecraft:piglin_brute"),
    ("minecraft:piglin_spawn_egg", "minecraft:piglin"),
    ("minecraft:pillager_spawn_egg", "minecraft:pillager"),
    ("minecraft:polar_bear_spawn_egg", "minecraft:polar_bear"),
    ("minecraft:pufferfish_spawn_egg", "minecraft:pufferfish"),
    ("minecraft:rabbit_spawn_egg", "minecraft:rabbit"),
    ("minecraft:ravager_spawn_egg", "minecraft:ravager"),
    ("minecraft:salmon_spawn_egg", "minecraft:salmon"),
    ("minecraft:sheep_spawn_egg", "minecraft:sheep"),
    ("minecraft:shulker_spawn_egg", "minecraft:shulker"),
    ("minecraft:silverfish_spawn_egg", "minecraft:silverfish"),
    (
        "minecraft:skeleton_horse_spawn_egg",
        "minecraft:skeleton_horse",
    ),
    ("minecraft:skeleton_spawn_egg", "minecraft:skeleton"),
    ("minecraft:slime_spawn_egg", "minecraft:slime"),
    ("minecraft:sniffer_spawn_egg", "minecraft:sniffer"),
    ("minecraft:snow_golem_spawn_egg", "minecraft:snow_golem"),
    ("minecraft:spider_spawn_egg", "minecraft:spider"),
    ("minecraft:spruce_boat", "minecraft:spruce_boat"),
    ("minecraft:spruce_chest_boat", "minecraft:spruce_chest_boat"),
    ("minecraft:squid_spawn_egg", "minecraft:squid"),
    ("minecraft:stray_spawn_egg", "minecraft:stray"),
    ("minecraft:strider_spawn_egg", "minecraft:strider"),
    ("minecraft:tadpole_spawn_egg", "minecraft:tadpole"),
    ("minecraft:tnt_minecart", "minecraft:tnt_minecart"),
    ("minecraft:trader_llama_spawn_egg", "minecraft:trader_llama"),
    (
        "minecraft:tropical_fish_spawn_egg",
        "minecraft:tropical_fish",
    ),
    ("minecraft:turtle_spawn_egg", "minecraft:turtle"),
    ("minecraft:vex_spawn_egg", "minecraft:vex"),
    ("minecraft:villager_spawn_egg", "minecraft:villager"),
    ("minecraft:vindicator_spawn_egg", "minecraft:vindicator"),
    (
        "minecraft:wandering_trader_spawn_egg",
        "minecraft:wandering_trader",
    ),
    ("minecraft:warden_spawn_egg", "minecraft:warden"),
    ("minecraft:witch_spawn_egg", "minecraft:witch"),
    (
        "minecraft:wither_skeleton_spawn_egg",
        "minecraft:wither_skeleton",
    ),
    ("minecraft:wither_spawn_egg", "minecraft:wither"),
    ("minecraft:wolf_spawn_egg", "minecraft:wolf"),
    ("minecraft:zoglin_spawn_egg", "minecraft:zoglin"),
    ("minecraft:zombie_horse_spawn_egg", "minecraft:zombie_horse"),
    ("minecraft:zombie_spawn_egg", "minecraft:zombie"),
    (
        "minecraft:zombie_villager_spawn_egg",
        "minecraft:zombie_villager",
    ),
    (
        "minecraft:zombified_piglin_spawn_egg",
        "minecraft:zombified_piglin",
    ),
];

const ITEM_BLOCK_ENTITIES: &[(&str, &str)] = &[
    ("minecraft:acacia_sign", "minecraft:sign"),
    ("minecraft:banner", "minecraft:banner"),
    ("minecraft:barrel", "minecraft:barrel"),
    ("minecraft:beacon", "minecraft:beacon"),
    ("minecraft:bed", "minecraft:bed"),
    ("minecraft:bee_nest", "minecraft:beehive"),
    ("minecraft:beehive", "minecraft:beehive"),
    ("minecraft:bell", "minecraft:bell"),
    ("minecraft:birch_sign", "minecraft:sign"),
    ("minecraft:black_banner", "minecraft:banner"),
    ("minecraft:black_bed", "minecraft:bed"),
    ("minecraft:black_shulker_box", "minecraft:shulker_box"),
    ("minecraft:blast_furnace", "minecraft:blast_furnace"),
    ("minecraft:blue_banner", "minecraft:banner"),
    ("minecraft:blue_bed", "minecraft:bed"),
    ("minecraft:blue_shulker_box", "minecraft:shulker_box"),
    ("minecraft:brewing_stand", "minecraft:brewing_stand"),
    ("minecraft:brown_banner", "minecraft:banner"),
    ("minecraft:brown_bed", "minecraft:bed"),
    ("minecraft:brown_shulker_box", "minecraft:shulker_box"),
    ("minecraft:campfire", "minecraft:campfire"),
    ("minecraft:chain_command_block", "minecraft:command_block"),
    ("minecraft:chest", "minecraft:chest"),
    ("minecraft:command_block", "minecraft:command_block"),
    ("minecraft:conduit", "minecraft:conduit"),
    ("minecraft:crafter", "minecraft:crafter"),
    ("minecraft:creeper_head", "minecraft:skull"),
    ("minecraft:crimson_sign", "minecraft:sign"),
    ("minecraft:cyan_banner", "minecraft:banner"),
    ("minecraft:cyan_bed", "minecraft:bed"),
    ("minecraft:cyan_shulker_box", "minecraft:shulker_box"),
    ("minecraft:dark_oak_sign", "minecraft:sign"),
    ("minecraft:daylight_detector", "minecraft:daylight_detector"),
    (
        "minecraft:daylight_detector_inverted",
        "minecraft:daylight_detector",
    ),
    ("minecraft:decorated_pot", "minecraft:decorated_pot"),
    ("minecraft:dispenser", "minecraft:dispenser"),
    ("minecraft:dragon_head", "minecraft:skull"),
    ("minecraft:dropper", "minecraft:dropper"),
    ("minecraft:end_gateway", "minecraft:end_gateway"),
    ("minecraft:end_portal", "minecraft:end_portal"),
    ("minecraft:ender_chest", "minecraft:ender_chest"),
    ("minecraft:enhanting_table", "minecraft:enchanting_table"),
    ("minecraft:flower_pot", "minecraft:flower_pot"),
    ("minecraft:furnace", "minecraft:furnace"),
    ("minecraft:gray_banner", "minecraft:banner"),
    ("minecraft:gray_bed", "minecraft:bed"),
    ("minecraft:gray_shulker_box", "minecraft:shulker_box"),
    ("minecraft:green_banner", "minecraft:banner"),
    ("minecraft:green_bed", "minecraft:bed"),
    ("minecraft:green_shulker_box", "minecraft:shulker_box"),
    ("minecraft:hopper", "minecraft:hopper"),
    ("minecraft:jigsaw", "minecraft:jigsaw"),
    ("minecraft:jukebox", "minecraft:jukebox"),
    ("minecraft:jungle_sign", "minecraft:sign"),
    ("minecraft:lectern", "minecraft:lectern"),
    ("minecraft:light_blue_banner", "minecraft:banner"),
    ("minecraft:light_blue_bed", "minecraft:bed"),
    ("minecraft:light_blue_shulker_box", "minecraft:shulker_box"),
    ("minecraft:light_gray_banner", "minecraft:banner"),
    ("minecraft:light_gray_bed", "minecraft:bed"),
    ("minecraft:light_gray_shulker_box", "minecraft:shulker_box"),
    ("minecraft:lime_banner", "minecraft:banner"),
    ("minecraft:lime_bed", "minecraft:bed"),
    ("minecraft:lime_shulker_box", "minecraft:shulker_box"),
    ("minecraft:lit_furnace", "minecraft:furnace"),
    ("minecraft:magenta_banner", "minecraft:banner"),
    ("minecraft:magenta_bed", "minecraft:bed"),
    ("minecraft:magenta_shulker_box", "minecraft:shulker_box"),
    ("minecraft:mob_spawner", "minecraft:mob_spawner"),
    ("minecraft:noteblock", "minecraft:noteblock"),
    ("minecraft:oak_sign", "minecraft:sign"),
    ("minecraft:orange_banner", "minecraft:banner"),
    ("minecraft:orange_bed", "minecraft:bed"),
    ("minecraft:orange_shulker_box", "minecraft:shulker_box"),
    ("minecraft:pink_banner", "minecraft:banner"),
    ("minecraft:pink_bed", "minecraft:bed"),
    ("minecraft:pink_shulker_box", "minecraft:shulker_box"),
    ("minecraft:piston_head", "minecraft:piston"),
    ("minecraft:player_head", "minecraft:skull"),
    ("minecraft:powered_comparator", "minecraft:comparator"),
    ("minecraft:purple_banner", "minecraft:banner"),
    ("minecraft:purple_bed", "minecraft:bed"),
    ("minecraft:purple_shulker_box", "minecraft:shulker_box"),
    ("minecraft:red_banner", "minecraft:banner"),
    ("minecraft:red_bed", "minecraft:bed"),
    ("minecraft:red_shulker_box", "minecraft:shulker_box"),
    (
        "minecraft:repeating_command_block",
        "minecraft:command_block",
    ),
    ("minecraft:sculk_sensor", "minecraft:sculk_sensor"),
    ("minecraft:shield", "minecraft:banner"),
    ("minecraft:shulker_box", "minecraft:shulker_box"),
    ("minecraft:sign", "minecraft:sign"),
    ("minecraft:silver_banner", "minecraft:banner"),
    ("minecraft:silver_bed", "minecraft:bed"),
    ("minecraft:silver_shulker_box", "minecraft:shulker_box"),
    ("minecraft:skeleton_skull", "minecraft:skull"),
    ("minecraft:skull", "minecraft:skull"),
    ("minecraft:smoker", "minecraft:smoker"),
    ("minecraft:spawner", "minecraft:mob_spawner"),
    ("minecraft:spruce_sign", "minecraft:sign"),
    ("minecraft:standing_banner", "minecraft:banner"),
    ("minecraft:standing_sign", "minecraft:sign"),
    ("minecraft:structure_block", "minecraft:structure_block"),
    ("minecraft:trapped_chest", "minecraft:chest"),
    ("minecraft:unpowered_comparator", "minecraft:comparator"),
    ("minecraft:wall_banner", "minecraft:banner"),
    ("minecraft:wall_sign", "minecraft:sign"),
    ("minecraft:warped_sign", "minecraft:sign"),
    ("minecraft:white_banner", "minecraft:banner"),
    ("minecraft:white_bed", "minecraft:bed"),
    ("minecraft:white_shulker_box", "minecraft:shulker_box"),
    ("minecraft:wither_skeleton_skull", "minecraft:skull"),
    ("minecraft:yellow_banner", "minecraft:banner"),
    ("minecraft:yellow_bed", "minecraft:bed"),
    ("minecraft:yellow_shulker_box", "minecraft:shulker_box"),
    ("minecraft:zombie_head", "minecraft:skull"),
];

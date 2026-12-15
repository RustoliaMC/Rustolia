use super::*;
use DataTypeId::*;

pub(super) fn register(r: &mut VersionRegistry) {
    register!(r, 3938 {
        0 Walker Entity["minecraft:spectral_arrow"] => ARROW_BLOCK;
        0 Walker Entity["minecraft:spectral_arrow"] => ARROW_ITEMS;
        0 Walker Entity["minecraft:arrow"] => ARROW_BLOCK;
        0 Walker Entity["minecraft:arrow"] => ARROW_ITEMS;
    });
    register!(r, 3939 {
        0 Converter LightweightLevel => on_map!(d, { remove_flag(d, "minecraft:update_1_21"); });
    });
    register!(r, 3943 {
        0 Converter Options => on_map!(d, {
            let raw = d.get("menuBackgroundBlurriness").and_then(NbtValue::as_str).unwrap_or("0.5");
            let value = raw.trim().parse::<f64>().map_or(5, |n| ((n * 10.0 + 0.5).floor() as i64) as i32);
            d.set("menuBackgroundBlurriness", value.to_string());
        });
    });
    register!(r, 3945 {
        0 Converter ItemStack => on_map!(d, {
            if let Some(m) = d.map_mut("components").and_then(|c| c.map_mut("minecraft:attribute_modifiers")) { remap_modifiers(m); }
        });
        0 Converter Entity => ATTRIBUTES;
        0 Converter Player => ATTRIBUTES;
        0 Converter TileEntity["minecraft:jukebox"] => on_map!(d, {
            let ticks = |k| d.get(k).and_then(NbtValue::as_i64).unwrap_or_default();
            let playing = ticks("TickCount").wrapping_sub(ticks("RecordStartTick"));
            for key in ["IsPlaying", "TickCount", "RecordStartTick"] { d.remove(key); }
            if playing > 0 { d.set("ticks_since_song_started", playing); }
        });
    });
    register!(r, 4054 {
        0 Converter TileEntity["minecraft:banner"] => OMINOUS_BANNER;
        0 Converter ItemStack["minecraft:white_banner"] => OMINOUS_BANNER;
    });
    register!(r, 4055 {
        0 Converter DataComponents => on_map!(d, {
            if let Some(m) = d.map_mut("minecraft:attribute_modifiers") { unprefix_attributes(m, "modifiers", "type"); }
        });
        0 Converter Entity => UNPREFIX;
        0 Converter Player => UNPREFIX;
    });
    register!(r, 4059 {
        0 Walker DataComponents => on_map!(d, c, { components::walk_components(d, c, 4059); });
        0 Converter DataComponents => on_map!(d, { food(d); });
    });
    register!(r, 4061 { 0 Converter TileEntity["minecraft:trial_spawner"] => on_map!(d, { spawner_config(d); }); });
    register!(r, 4064 {
        0 Converter ItemStack => on_map!(d, {
            if let Some(c) = d.map_mut("components") {
                if c.remove("minecraft:fire_resistant").is_some() {
                    c.set("minecraft:damage_resistant", compound!("types": "#minecraft:is_fire"));
                }
            }
        });
    });
    register!(r, 4067 {
        0 Walker Entity["minecraft:oak_chest_boat"] => early::ITEMS;
        0 Walker Entity["minecraft:spruce_chest_boat"] => early::ITEMS;
        0 Walker Entity["minecraft:birch_chest_boat"] => early::ITEMS;
        0 Walker Entity["minecraft:jungle_chest_boat"] => early::ITEMS;
        0 Walker Entity["minecraft:acacia_chest_boat"] => early::ITEMS;
        0 Walker Entity["minecraft:cherry_chest_boat"] => early::ITEMS;
        0 Walker Entity["minecraft:dark_oak_chest_boat"] => early::ITEMS;
        0 Walker Entity["minecraft:mangrove_chest_boat"] => early::ITEMS;
        0 Walker Entity["minecraft:bamboo_chest_raft"] => early::ITEMS;
        0 Converter ItemStack => on_map!(d, { boat_item(d); });
        0 Converter Entity => on_map!(d, { boat_entity(d); });
        0 Converter LightweightLevel => on_map!(d, { remove_flag(d, "minecraft:bundle"); });
    });
    register!(r, 4068 {
        0 Converter ItemStack => on_map!(d, { if let Some(c) = d.map_mut("components") { lock(c, "minecraft:lock", "minecraft:lock"); } });
        0 Converter TileEntity => on_map!(d, { lock(d, "Lock", "lock"); });
    });
    register!(r, 4070 { 0 Walker Entity["minecraft:pale_oak_chest_boat"] => early::ITEMS; });
    register!(r, 4071 {});
    register!(r, 4081 { 0 Converter Entity["minecraft:salmon"] => on_map!(d, { if d.str("type") != "large" { d.set("type", "medium"); } }); });
    register!(r, 4173 { 0 Converter Entity => on_map!(d, { d.rename("TNTFuse", "fuse"); }); });
    register!(r, 4175 {
        0 Converter DataComponents => on_map!(d, {
            if let Some(e) = d.map_mut("minecraft:equippable") { e.rename("model", "asset_id"); }
            if let Some(n) = d.number("minecraft:custom_model_data") {
                d.set("minecraft:custom_model_data", compound!("floats": vec![NbtValue::from(n as f32)]));
            }
        });
    });
    register!(r, 4176 {
        0 Converter TileEntity => on_map!(d, { fix_lock(d, "lock"); });
        0 Converter DataComponents => on_map!(d, { fix_lock(d, "minecraft:lock"); });
    });
    register!(r, 4180 { 0 Converter LightweightLevel => on_map!(d, { remove_flag(d, "minecraft:winter_drop"); }); });
    register!(r, 4181 {
        0 Converter TileEntity["minecraft:furnace"] => FURNACE;
        0 Converter TileEntity["minecraft:smoker"] => FURNACE;
        0 Converter TileEntity["minecraft:blast_furnace"] => FURNACE;
    });
    register!(r, 4185 { 0 Converter Chunk => latest::BLENDING; });
    register!(r, 4187 {
        0 Converter Entity["minecraft:villager"] => FOLLOW_48;
        0 Converter Entity["minecraft:bee"] => FOLLOW_48;
        0 Converter Entity["minecraft:allay"] => FOLLOW_48;
        0 Converter Entity["minecraft:llama"] => FOLLOW_48;
        0 Converter Entity["minecraft:piglin_brute"] => on_map!(d, { follow(d, 16.0, 12.0); });
        0 Converter Entity["minecraft:warden"] => on_map!(d, { follow(d, 16.0, 24.0); });
    });
}

type Op = fn(&mut NbtValue, Context<'_>);
const ARROW_BLOCK: Op = on_map!(d, c, {
    c.field(BlockState, d, "inBlockState");
});
const ARROW_ITEMS: Op = on_map!(d, c, {
    c.fields(ItemStack, d, &["item", "weapon"]);
});
const ATTRIBUTES: Op = on_map!(d, {
    entity_attributes(d);
});
const OMINOUS_BANNER: Op = on_map!(d, {
    if let Some(c) = d.map_mut("components") {
        if text::translation(c.str("minecraft:item_name")).as_deref()
            == Some("block.minecraft.ominous_banner")
        {
            c.set("minecraft:rarity", "uncommon");
            c.set(
                "minecraft:item_name",
                text::translatable("block.minecraft.ominous_banner"),
            );
        }
    }
});
const UNPREFIX: Op = on_map!(d, {
    unprefix_attributes(d, "attributes", "id");
});
const FOLLOW_48: Op = on_map!(d, {
    follow(d, 48.0, 16.0);
});
const FURNACE: Op = on_map!(d, {
    d.rename_all(&[
        ("CookTime", "cooking_time_spent"),
        ("CookTimeTotal", "cooking_total_time"),
        ("BurnTime", "lit_time_remaining"),
    ]);
    if let Some(v) = d.get("lit_time_remaining").cloned() {
        d.set("lit_total_time", v);
    }
});

pub(super) fn remove_flag(d: &mut MapTag, flag: &str) {
    if let Some(enabled) = d.list_mut("enabled_features") {
        let mut removed = Vec::new();
        enabled.retain(|v| {
            if v.as_str() == Some(flag) {
                removed.push(v.clone());
                false
            } else {
                true
            }
        });
        if !removed.is_empty() {
            if let Some(list) = d.list_mut("removed_features") {
                list.extend(removed);
            } else {
                d.set("removed_features", removed);
            }
        }
    }
}

fn uuid(tag: Option<&NbtValue>) -> Option<String> {
    let NbtValue::IntArray(list) = tag? else {
        return None;
    };
    let [a, b, c, d] = list.as_slice() else {
        return None;
    };
    let (a, b, c, d) = (*a as u32, *b as u32, *c as u32, *d as u32);
    Some(format!(
        "{a:08x}-{:04x}-{:04x}-{:04x}-{:04x}{d:08x}",
        b >> 16,
        b & 65535,
        c >> 16,
        c & 65535
    ))
}

fn remap_modifiers(m: &mut MapTag) {
    let Some(old) = m.list_mut("modifiers") else {
        return;
    };
    let mut output: Vec<NbtValue> = Vec::with_capacity(old.len());
    let mut positions = std::collections::HashMap::<String, usize>::new();
    for item in std::mem::take(old) {
        let NbtValue::Compound(mut item) = item else {
            output.push(item);
            continue;
        };
        let uuid = uuid(item.get("uuid"));
        let by_uuid = uuid.as_deref().and_then(|s| lookup(UUID_IDS, s));
        let by_name = lookup(NAME_IDS, item.str("name"));
        let id = if let Some(id) = by_uuid.or(by_name) {
            item.remove("uuid");
            item.remove("name");
            id.to_owned()
        } else {
            format!("minecraft:{}", uuid.as_deref().unwrap_or("unknown"))
        };
        item.set("id", id.clone());
        if let Some(&index) = positions.get(&id) {
            if let Some(previous) = output.get_mut(index) {
                if by_uuid.is_none() && by_name.is_some() {
                    if let Some(previous) = previous.as_map_mut() {
                        previous.set(
                            "amount",
                            previous.number("amount").unwrap_or_default()
                                + item.number("amount").unwrap_or_default(),
                        );
                    }
                } else {
                    *previous = item.into();
                }
            }
        } else {
            positions.insert(id, output.len());
            output.push(item.into());
        }
    }
    *old = output;
}

fn entity_attributes(d: &mut MapTag) {
    d.rename("Attributes", "attributes");
    for attr in d.maps_mut("attributes") {
        attr.rename_all(&[("Name", "id"), ("Base", "base"), ("Modifiers", "modifiers")]);
        for modifier in attr.maps_mut("modifiers") {
            modifier.rename_all(&[("UUID", "uuid"), ("Name", "name"), ("Amount", "amount")]);
            let operation = match modifier.int("Operation", 0) {
                0 => "add_value",
                1 => "add_multiplied_base",
                2 => "add_multiplied_total",
                _ => "invalid",
            };
            modifier.remove("Operation");
            modifier.set("operation", operation);
        }
        remap_modifiers(attr);
    }
}

fn unprefix_attributes(d: &mut MapTag, list: &str, field: &str) {
    for item in d.maps_mut(list) {
        rename_string(item, field, |raw| {
            let s = namespaced(raw);
            ["generic.", "horse.", "player.", "zombie."]
                .into_iter()
                .find_map(|prefix| {
                    s.strip_prefix("minecraft:")?
                        .strip_prefix(prefix)
                        .map(|id| format!("minecraft:{id}"))
                })
        });
    }
}

fn food(d: &mut MapTag) {
    let Some(food) = d.map_mut("minecraft:food") else {
        return;
    };
    let seconds = food.number("eat_seconds").map_or(1.6f32, |n| n as f32);
    food.remove("eat_seconds");
    let effects: Vec<NbtValue> = if let Some(NbtValue::List(old)) = food.remove("effects") {
        old.into_iter().filter_map(|v| {
            let mut e = match v { NbtValue::Compound(e) => e, _ => return None };
            let effects = e.remove("effect").into_iter().collect::<Vec<_>>();
            let probability = e.number("probability").map_or(1.0f32, |n| n as f32);
            Some(compound!("type": "minecraft:apply_effects", "effects": effects, "probability": probability).into())
        }).collect()
    } else {
        Vec::new()
    };
    let remainder = food.remove("using_converts_to");
    if let Some(v) = remainder {
        d.set("minecraft:use_remainder", v);
    }
    d.set(
        "minecraft:consumable",
        compound!("consume_seconds": seconds, "on_consume_effects": effects),
    );
}

fn merge(base: &mut MapTag, overriding: &MapTag) {
    for (key, value) in overriding {
        if let (Some(base), Some(next)) = (base.map_mut(key), value.as_map()) {
            merge(base, next);
        } else {
            base.set(key, value.clone());
        }
    }
}

fn spawner_config(d: &mut MapTag) {
    type Config = (MapTag, MapTag, MapTag, MapTag, &'static str);
    static CONFIGS: std::sync::OnceLock<Vec<Config>> = std::sync::OnceLock::new();
    let (Some(normal), Some(ominous)) = (d.map("normal_config"), d.map("ominous_config")) else {
        return;
    };
    let configs = CONFIGS.get_or_init(|| {
        TRIAL_CONFIGS
            .iter()
            .filter_map(|&(id, normal, ominous)| {
                let normal = parse::snbt(normal)?;
                let ominous = parse::snbt(ominous)?;
                let mut merged = normal.clone();
                merge(&mut merged, &ominous);
                let mut trimmed = merged.clone();
                for (key, default) in [
                    ("spawn_range", 4.0),
                    ("total_mobs", 6.0),
                    ("simultaneous_mobs", 2.0),
                    ("total_mobs_added_per_player", 2.0),
                    ("simultaneous_mobs_added_per_player", 1.0),
                    ("ticks_between_spawn", 40.0),
                ] {
                    if trimmed.number(key) == Some(default) {
                        trimmed.remove(key);
                    }
                }
                Some((normal, ominous, merged, trimmed, id))
            })
            .collect()
    });
    if let Some((_, _, _, _, id)) = configs.iter().find(|(n, o, merged, trimmed, _)| {
        n == normal && (o == ominous || merged == ominous || trimmed == ominous)
    }) {
        d.set("normal_config", format!("minecraft:{id}/normal"));
        d.set("ominous_config", format!("minecraft:{id}/ominous"));
    }
}

const BOATS: &[&str] = &[
    "oak", "spruce", "birch", "jungle", "acacia", "cherry", "dark_oak", "mangrove", "bamboo",
];

fn boat_id(kind: &str, chest: bool) -> String {
    let storage = if chest { "_chest" } else { "" };
    let hull = if kind == "bamboo" { "raft" } else { "boat" };
    format!("{kind}{storage}_{hull}")
}

fn boat_item(d: &mut MapTag) {
    let id = d.str("id");
    if let Some(kind) = BOATS
        .iter()
        .find(|kind| boat_id(kind, false) == id || boat_id(kind, true) == id)
    {
        if let Some(e) = d
            .map_mut("components")
            .and_then(|c| c.map_mut("minecraft:entity_data"))
        {
            e.set("Type", *kind);
        }
    }
}

fn boat_entity(d: &mut MapTag) {
    let chest = match d.str("id") {
        "minecraft:boat" => false,
        "minecraft:chest_boat" => true,
        _ => return,
    };
    let old = d.remove("Type");
    let raw = old.as_ref().and_then(NbtValue::as_str).unwrap_or_default();
    let id = if BOATS.contains(&raw) {
        boat_id(raw, chest)
    } else if chest {
        "minecraft:oak_chest_boat".to_owned()
    } else {
        "minecraft:oak_boat".to_owned()
    };
    d.set("id", id);
}

fn lock(d: &mut MapTag, src: &str, dst: &str) {
    if let Some(NbtValue::String(raw)) = d.remove(src) {
        if !raw.is_empty() {
            let escaped = raw.replace('\\', "\\\\").replace('"', "\\\"");
            d.set(
                dst,
                compound!("components": compound!("minecraft:custom_name": escaped)),
            );
        }
    }
}

fn fix_lock(d: &mut MapTag, key: &str) {
    if d.map(key)
        .filter(|l| l.len() == 1)
        .and_then(|l| l.map("components"))
        .is_some_and(|c| c.len() == 1 && c.str("minecraft:custom_name") == "\"\"")
    {
        d.remove(key);
    }
}

fn follow(d: &mut MapTag, old: f64, new: f64) {
    for attr in d.maps_mut("attributes") {
        if namespaced(attr.str("id")) == "minecraft:follow_range" {
            let current = attr.number("base").unwrap_or_default();
            attr.set("base", if current == old { new } else { current });
        }
    }
}

const UUID_IDS: &[(&str, &str)] = &[
    (
        "736565d2-e1a7-403d-a3f8-1aeb3e302542",
        "minecraft:creative_mode_block_range",
    ),
    (
        "98491ef6-97b1-4584-ae82-71a8cc85cf73",
        "minecraft:creative_mode_entity_range",
    ),
    (
        "91aeaa56-376b-4498-935b-2f7f68070635",
        "minecraft:effect.speed",
    ),
    (
        "7107de5e-7ce8-4030-940e-514c1f160890",
        "minecraft:effect.slowness",
    ),
    (
        "af8b6e3f-3328-4c0a-aa36-5ba2bb9dbef3",
        "minecraft:effect.haste",
    ),
    (
        "55fced67-e92a-486e-9800-b47f202c4386",
        "minecraft:effect.mining_fatigue",
    ),
    (
        "648d7064-6a60-4f59-8abe-c2c23a6dd7a9",
        "minecraft:effect.strength",
    ),
    (
        "c0105bf3-aef8-46b0-9ebc-92943757ccbe",
        "minecraft:effect.jump_boost",
    ),
    (
        "22653b89-116e-49dc-9b6b-9971489b5be5",
        "minecraft:effect.weakness",
    ),
    (
        "5d6f0ba2-1186-46ac-b896-c61c5cee99cc",
        "minecraft:effect.health_boost",
    ),
    (
        "eae29cf0-701e-4ed6-883a-96f798f3dab5",
        "minecraft:effect.absorption",
    ),
    (
        "03c3c89d-7037-4b42-869f-b146bcb64d2e",
        "minecraft:effect.luck",
    ),
    (
        "cc5af142-2bd2-4215-b636-2605aed11727",
        "minecraft:effect.unluck",
    ),
    ("6555be74-63b3-41f1-a245-77833b3c2562", "minecraft:evil"),
    (
        "1eaf83ff-7207-4596-b37a-d7a07b3ec4ce",
        "minecraft:powder_snow",
    ),
    (
        "662a6b8d-da3e-4c1c-8813-96ea6097278d",
        "minecraft:sprinting",
    ),
    (
        "020e0dfb-87ae-4653-9556-831010e291a0",
        "minecraft:attacking",
    ),
    ("766bfa64-11f3-11ea-8d71-362b9e155667", "minecraft:baby"),
    ("7e0292f2-9434-48d5-a29f-9583af7df27f", "minecraft:covered"),
    (
        "9e362924-01de-4ddd-a2b2-d0f7a405a174",
        "minecraft:suffocating",
    ),
    ("5cd17e52-a79a-43d3-a529-90fde04b181e", "minecraft:drinking"),
    ("b9766b59-9566-4402-bc1f-2ee2a276d836", "minecraft:baby"),
    (
        "49455a49-7ec5-45ba-b886-3b90b23a1718",
        "minecraft:attacking",
    ),
    (
        "845db27c-c624-495f-8c9f-6020a9a58b6b",
        "minecraft:armor.boots",
    ),
    (
        "d8499b04-0e66-4726-ab29-64469d734e0d",
        "minecraft:armor.leggings",
    ),
    (
        "9f3d476d-c118-4544-8365-64846904b48e",
        "minecraft:armor.chestplate",
    ),
    (
        "2ad3f246-fee1-4e67-b886-69fd380bb150",
        "minecraft:armor.helmet",
    ),
    (
        "c1c72771-8b8e-ba4a-ace0-81a93c8928b2",
        "minecraft:armor.body",
    ),
    (
        "b572ecd2-ac0c-4071-abde-9594af072a37",
        "minecraft:enchantment.fire_protection",
    ),
    (
        "40a9968f-5c66-4e2f-b7f4-2ec2f4b3e450",
        "minecraft:enchantment.blast_protection",
    ),
    (
        "07a65791-f64d-4e79-86c7-f83932f007ec",
        "minecraft:enchantment.respiration",
    ),
    (
        "60b1b7db-fffd-4ad0-817c-d6c6a93d8a45",
        "minecraft:enchantment.aqua_affinity",
    ),
    (
        "11dc269a-4476-46c0-aff3-9e17d7eb6801",
        "minecraft:enchantment.depth_strider",
    ),
    (
        "87f46a96-686f-4796-b035-22e16ee9e038",
        "minecraft:enchantment.soul_speed",
    ),
    (
        "b9716dbd-50df-4080-850e-70347d24e687",
        "minecraft:enchantment.soul_speed",
    ),
    (
        "92437d00-c3a7-4f2e-8f6c-1f21585d5dd0",
        "minecraft:enchantment.swift_sneak",
    ),
    (
        "5d3d087b-debe-4037-b53e-d84f3ff51f17",
        "minecraft:enchantment.sweeping_edge",
    ),
    (
        "3ceb37c0-db62-46b5-bd02-785457b01d96",
        "minecraft:enchantment.efficiency",
    ),
    (
        "cb3f55d3-645c-4f38-a497-9c13a33db5cf",
        "minecraft:base_attack_damage",
    ),
    (
        "fa233e1c-4180-4865-b01b-bcce9785aca3",
        "minecraft:base_attack_speed",
    ),
];

const NAME_IDS: &[(&str, &str)] = &[
    ("Random spawn bonus", "minecraft:random_spawn_bonus"),
    (
        "Random zombie-spawn bonus",
        "minecraft:zombie_random_spawn_bonus",
    ),
    ("Leader zombie bonus", "minecraft:leader_zombie_bonus"),
    (
        "Zombie reinforcement callee charge",
        "minecraft:reinforcement_callee_charge",
    ),
    (
        "Zombie reinforcement caller charge",
        "minecraft:reinforcement_caller_charge",
    ),
];

const TRIAL_CONFIGS: &[(&str, &str, &str)] = &[
    (
        "trial_chamber/breeze",
        r#"{simultaneous_mobs: 1.0f, simultaneous_mobs_added_per_player: 0.5f, spawn_potentials: [{data: {entity: {id: "minecraft:breeze"}}, weight: 1}], ticks_between_spawn: 20, total_mobs: 2.0f, total_mobs_added_per_player: 1.0f}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}], simultaneous_mobs: 2.0f, total_mobs: 4.0f}"#,
    ),
    (
        "trial_chamber/melee/husk",
        r#"{simultaneous_mobs: 3.0f, simultaneous_mobs_added_per_player: 0.5f, spawn_potentials: [{data: {entity: {id: "minecraft:husk"}}, weight: 1}], ticks_between_spawn: 20}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}], spawn_potentials: [{data: {entity: {id: "minecraft:husk"}, equipment: {loot_table: "minecraft:equipment/trial_chamber_melee", slot_drop_chances: 0.0f}}, weight: 1}]}"#,
    ),
    (
        "trial_chamber/melee/spider",
        r#"{simultaneous_mobs: 3.0f, simultaneous_mobs_added_per_player: 0.5f, spawn_potentials: [{data: {entity: {id: "minecraft:spider"}}, weight: 1}], ticks_between_spawn: 20}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}],simultaneous_mobs: 4.0f, total_mobs: 12.0f}"#,
    ),
    (
        "trial_chamber/melee/zombie",
        r#"{simultaneous_mobs: 3.0f, simultaneous_mobs_added_per_player: 0.5f, spawn_potentials: [{data: {entity: {id: "minecraft:zombie"}}, weight: 1}], ticks_between_spawn: 20}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}],spawn_potentials: [{data: {entity: {id: "minecraft:zombie"}, equipment: {loot_table: "minecraft:equipment/trial_chamber_melee", slot_drop_chances: 0.0f}}, weight: 1}]}"#,
    ),
    (
        "trial_chamber/ranged/poison_skeleton",
        r#"{simultaneous_mobs: 3.0f, simultaneous_mobs_added_per_player: 0.5f, spawn_potentials: [{data: {entity: {id: "minecraft:bogged"}}, weight: 1}], ticks_between_spawn: 20}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}],spawn_potentials: [{data: {entity: {id: "minecraft:bogged"}, equipment: {loot_table: "minecraft:equipment/trial_chamber_ranged", slot_drop_chances: 0.0f}}, weight: 1}]}"#,
    ),
    (
        "trial_chamber/ranged/skeleton",
        r#"{simultaneous_mobs: 3.0f, simultaneous_mobs_added_per_player: 0.5f, spawn_potentials: [{data: {entity: {id: "minecraft:skeleton"}}, weight: 1}], ticks_between_spawn: 20}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}], spawn_potentials: [{data: {entity: {id: "minecraft:skeleton"}, equipment: {loot_table: "minecraft:equipment/trial_chamber_ranged", slot_drop_chances: 0.0f}}, weight: 1}]}"#,
    ),
    (
        "trial_chamber/ranged/stray",
        r#"{simultaneous_mobs: 3.0f, simultaneous_mobs_added_per_player: 0.5f, spawn_potentials: [{data: {entity: {id: "minecraft:stray"}}, weight: 1}], ticks_between_spawn: 20}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}], spawn_potentials: [{data: {entity: {id: "minecraft:stray"}, equipment: {loot_table: "minecraft:equipment/trial_chamber_ranged", slot_drop_chances: 0.0f}}, weight: 1}]}"#,
    ),
    (
        "trial_chamber/slow_ranged/poison_skeleton",
        r#"{simultaneous_mobs: 4.0f, simultaneous_mobs_added_per_player: 2.0f, spawn_potentials: [{data: {entity: {id: "minecraft:bogged"}}, weight: 1}], ticks_between_spawn: 160}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}], spawn_potentials: [{data: {entity: {id: "minecraft:bogged"}, equipment: {loot_table: "minecraft:equipment/trial_chamber_ranged", slot_drop_chances: 0.0f}}, weight: 1}]}"#,
    ),
    (
        "trial_chamber/slow_ranged/skeleton",
        r#"{simultaneous_mobs: 4.0f, simultaneous_mobs_added_per_player: 2.0f, spawn_potentials: [{data: {entity: {id: "minecraft:skeleton"}}, weight: 1}], ticks_between_spawn: 160}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}], spawn_potentials: [{data: {entity: {id: "minecraft:skeleton"}, equipment: {loot_table: "minecraft:equipment/trial_chamber_ranged", slot_drop_chances: 0.0f}}, weight: 1}]}"#,
    ),
    (
        "trial_chamber/slow_ranged/stray",
        r#"{simultaneous_mobs: 4.0f, simultaneous_mobs_added_per_player: 2.0f, spawn_potentials: [{data: {entity: {id: "minecraft:stray"}}, weight: 1}], ticks_between_spawn: 160}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}],spawn_potentials: [{data: {entity: {id: "minecraft:stray"}, equipment: {loot_table: "minecraft:equipment/trial_chamber_ranged", slot_drop_chances: 0.0f}}, weight: 1}]}"#,
    ),
    (
        "trial_chamber/small_melee/baby_zombie",
        r#"{simultaneous_mobs: 2.0f, simultaneous_mobs_added_per_player: 0.5f, spawn_potentials: [{data: {entity: {IsBaby: 1b, id: "minecraft:zombie"}}, weight: 1}], ticks_between_spawn: 20}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}], spawn_potentials: [{data: {entity: {IsBaby: 1b, id: "minecraft:zombie"}, equipment: {loot_table: "minecraft:equipment/trial_chamber_melee", slot_drop_chances: 0.0f}}, weight: 1}]}"#,
    ),
    (
        "trial_chamber/small_melee/cave_spider",
        r#"{simultaneous_mobs: 3.0f, simultaneous_mobs_added_per_player: 0.5f, spawn_potentials: [{data: {entity: {id: "minecraft:cave_spider"}}, weight: 1}], ticks_between_spawn: 20}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}], simultaneous_mobs: 4.0f, total_mobs: 12.0f}"#,
    ),
    (
        "trial_chamber/small_melee/silverfish",
        r#"{simultaneous_mobs: 3.0f, simultaneous_mobs_added_per_player: 0.5f, spawn_potentials: [{data: {entity: {id: "minecraft:silverfish"}}, weight: 1}], ticks_between_spawn: 20}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}], simultaneous_mobs: 4.0f, total_mobs: 12.0f}"#,
    ),
    (
        "trial_chamber/small_melee/slime",
        r#"{simultaneous_mobs: 3.0f, simultaneous_mobs_added_per_player: 0.5f, spawn_potentials: [{data: {entity: {Size: 1, id: "minecraft:slime"}}, weight: 3}, {data: {entity: {Size: 2, id: "minecraft:slime"}}, weight: 1}], ticks_between_spawn: 20}"#,
        r#"{loot_tables_to_eject: [{data: "minecraft:spawners/ominous/trial_chamber/key", weight: 3}, {data: "minecraft:spawners/ominous/trial_chamber/consumables", weight: 7}], simultaneous_mobs: 4.0f, total_mobs: 12.0f}"#,
    ),
];

use super::*;
use DataTypeId::*;
use components::{edit_map, take};

pub(super) fn register(r: &mut VersionRegistry) {
    register!(r, 4293 { 0 Converter Entity => on_map!(d, { drop_chances(d); }); });
    register!(r, 4294 {
        0 Converter BlockState => on_map!(d, {
            if d.str("Name") == "minecraft:creaking_heart" {
                if let Some(p) = d.map_mut("Properties") {
                    if let Some(active) = p.get("active").and_then(NbtValue::as_str) {
                        let state = if active == "true" { "awake" } else { "uprooted" };
                        p.remove("active"); p.set("creaking_heart_state", state);
                    }
                }
            }
        });
    });
    register!(r, 4295 { 0 Converter Chunk => latest::BLENDING; });
    register!(r, 4296 {
        0 Converter Entity["minecraft:area_effect_cloud"] => on_map!(d, { d.set("potion_duration_scale", 0.25f32); });
    });
    register!(r, 4297 {
        0 Converter SavedDataTickets => on_map!(d, {
            if let Some(data) = d.map_mut("data") {
                if matches!(data.get("Forced"), Some(NbtValue::LongArray(_))) {
                    if let Some(NbtValue::LongArray(forced)) = data.remove("Forced") {
                        data.set("tickets", forced.into_iter().map(|pos| {
                            compound!("type": "minecraft:forced", "level": 31, "ticks_left": 0i64, "chunk_pos": pos).into()
                        }).collect::<Vec<NbtValue>>());
                    }
                }
            }
        });
    });
    register!(r, 4299 { 0 Converter ItemStack => on_map!(d, { variants(d); }); });
    register!(r, 4300 {
        0 Converter Entity => on_map!(d, { saddle(d); });
        0 Walker Entity["minecraft:llama"] => early::ITEMS;
        0 Walker Entity["minecraft:trader_llama"] => early::ITEMS;
        0 Walker Entity["minecraft:donkey"] => early::ITEMS;
        0 Walker Entity["minecraft:mule"] => early::ITEMS;
        0 Walker Entity["minecraft:horse"] => |_, _| {};
        0 Walker Entity["minecraft:skeleton_horse"] => |_, _| {};
        0 Walker Entity["minecraft:zombie_horse"] => |_, _| {};
    });
    register!(r, 4301 {
        0 Converter EntityEquipment => on_map!(d, { equipment(d); });
        0 Walker EntityEquipment => on_map!(d, c, {
            if let Some(e) = d.map_mut("equipment") {
                c.fields(ItemStack, e, &["mainhand", "offhand", "feet", "legs", "chest", "head", "body", "saddle"]);
            }
        });
    });
    register!(r, 4302 {
        0 Walker TileEntity["minecraft:test_instance_block"] => on_map!(d, c, { c.field(TextComponent, d, "data"); });
        0 Walker TileEntity["minecraft:test_instance_block"] => on_map!(d, c, { c.list(TextComponent, d, "errors"); });
    });
    register!(r, 4303 {
        0 Converter Entity => FALL;
        0 Converter Player => FALL;
    });
    register!(r, 4305 {
        0 Converter BlockState => on_map!(d, {
            if d.str("Name") == "minecraft:test_block" {
                if let Some(p) = d.map_mut("Properties") {
                    if p.get("test_block_mode").and_then(NbtValue::as_str).is_some() { p.rename("test_block_mode", "mode"); }
                }
            }
        });
    });
    register!(r, 4306 {
        0 Converter Entity["minecraft:potion"] => on_map!(d, {
            let lingering = d.map("Item").is_some_and(|i| i.str("id") == "minecraft:lingering_potion");
            d.set("id", if lingering { "minecraft:lingering_potion" } else { "minecraft:splash_potion" });
        });
        0 Walker Entity["minecraft:splash_potion"] => POTION;
        0 Walker Entity["minecraft:lingering_potion"] => POTION;
        0 Walker Entity["minecraft:potion"] => |_, _| {};
    });
    register!(r, 4307 {
        0 Converter DataComponents => on_map!(d, { tooltip(d); });
        0 Walker DataComponents => on_map!(d, c, { components::walk_components(d, c, 4307); });
    });
    register!(r, 4309 {
        0 Converter SavedDataRaids => on_map!(d, { raids(d); });
        0 Converter SavedDataTickets => on_map!(d, {
            if let Some(data) = d.map_mut("data") {
                for ticket in data.maps_mut("tickets") {
                    if let Some(pos) = ticket.get("chunk_pos") {
                        let n = pos.as_i64().unwrap_or_default();
                        ticket.set("chunk_pos", vec![n as i32, (n >> 32) as i32]);
                    }
                }
            }
        });
    });
    register!(r, 4311 {
        0 Converter Advancements => on_map!(d, { d.rename("minecraft:nether/use_lodestone", "minecraft:adventure/use_lodestone"); });
    });
    register!(r, 4312 {
        0 Converter Player => on_map!(d, { player_equipment(d); });
        0 Walker Player => |v, c| traversal::player(v, c);
    });
    register!(r, 4314 {
        0 Converter Player => SLEEPING;
        0 Converter Player => on_map!(d, { respawn(d); });
        0 Converter Entity => SLEEPING;
        0 Converter Entity["minecraft:vex"] => on_map!(d, {
            move_position(d, ["BoundX", "BoundY", "BoundZ"], "bound_pos"); d.rename("LifeTicks", "life_ticks");
        });
        0 Converter Entity["minecraft:phantom"] => on_map!(d, {
            move_position(d, ["AX", "AY", "AZ"], "anchor_pos"); d.rename("Size", "size");
        });
        0 Converter Entity["minecraft:turtle"] => on_map!(d, {
            for key in ["TravelPosX", "TravelPosY", "TravelPosZ"] { d.remove(key); }
            move_position(d, ["HomePosX", "HomePosY", "HomePosZ"], "home_pos"); d.rename("HasEgg", "has_egg");
        });
        0 Converter Entity["minecraft:item_frame"] => ATTACHED;
        0 Converter Entity["minecraft:glow_item_frame"] => ATTACHED;
        0 Converter Entity["minecraft:painting"] => ATTACHED;
        0 Converter Entity["minecraft:leash_knot"] => ATTACHED;
    });
}

type Op = fn(&mut NbtValue, Context<'_>);
const FALL: Op = on_map!(d, {
    if let Some(v) = d.remove("FallDistance") {
        d.set(
            "fall_distance",
            f64::from(v.as_f64().unwrap_or_default() as f32),
        );
    }
});
const POTION: Op = on_map!(d, c, {
    c.field(ItemStack, d, "Item");
});
const SLEEPING: Op = on_map!(d, {
    move_position(d, ["SleepingX", "SleepingY", "SleepingZ"], "sleeping_pos");
});
const ATTACHED: Op = on_map!(d, {
    move_position(d, ["TileX", "TileY", "TileZ"], "block_pos");
});
const SLOTS: [(&str, &[&str]); 2] = [
    ("ArmorItems", &["feet", "legs", "chest", "head"]),
    ("HandItems", &["mainhand", "offhand"]),
];

fn drop_chances(d: &mut MapTag) {
    const DEFAULT: f32 = 0.085;
    let mut chances = MapTag::new();
    for (key, slots) in [
        ("ArmorDropChances", SLOTS[0].1),
        ("HandDropChances", SLOTS[1].1),
    ] {
        if let Some(NbtValue::List(list)) = d.remove(key) {
            for (slot, v) in slots.iter().zip(list) {
                let chance = v.as_f64().map_or(DEFAULT, |n| n as f32);
                if chance != DEFAULT {
                    chances.set(*slot, chance);
                }
            }
        }
    }
    let chance = d
        .remove("body_armor_drop_chance")
        .and_then(|v| v.as_f64())
        .map_or(DEFAULT, |v| v as f32);
    if chance != DEFAULT {
        chances.set("body", chance);
    }
    if !chances.is_empty() {
        d.set("drop_chances", chances);
    }
}

fn variants(d: &mut MapTag) {
    let id = d.str("id").to_owned();
    let Some(c) = d.map_mut("components") else {
        return;
    };
    if id == "minecraft:painting" {
        if let Some(e) = c
            .map_mut("minecraft:entity_data")
            .filter(|e| e.str("id") == "minecraft:painting")
        {
            let variant = e.remove("variant");
            if e.len() == 1 {
                c.remove("minecraft:entity_data");
            }
            if let Some(v) = variant {
                c.set("minecraft:painting/variant", v);
            }
        }
        return;
    }
    let Some(bucket) = c.map_mut("minecraft:bucket_entity_data") else {
        return;
    };
    match id.as_str() {
        "minecraft:axolotl_bucket" if bucket.number("Variant").is_some() => {
            let n = bucket.int("Variant", 0);
            bucket.remove("Variant");
            let variant = ["lucy", "wild", "gold", "cyan", "blue"]
                .get(n as usize)
                .copied()
                .unwrap_or("lucy");
            c.set("minecraft:axolotl/variant", variant);
        }
        "minecraft:salmon_bucket" => {
            if let Some(v) = bucket.remove("type") {
                c.set("minecraft:salmon/size", v);
            }
        }
        "minecraft:tropical_fish_bucket" if bucket.number("BucketVariantTag").is_some() => {
            let n = bucket.int("BucketVariantTag", 0);
            bucket.remove("BucketVariantTag");
            let pattern = match n & 65535 {
                1 => "flopper",
                256 => "sunstreak",
                257 => "stripey",
                512 => "snooper",
                513 => "glitter",
                768 => "dasher",
                769 => "blockfish",
                1024 => "brinely",
                1025 => "betty",
                1280 => "spotty",
                1281 => "clayfish",
                _ => "kob",
            };
            c.set("minecraft:tropical_fish/pattern", pattern);
            c.set(
                "minecraft:tropical_fish/base_color",
                components::color((n >> 16) & 255),
            );
            c.set(
                "minecraft:tropical_fish/pattern_color",
                components::color((n >> 24) & 255),
            );
        }
        _ => {}
    }
}

fn saddle(d: &mut MapTag) {
    match d.str("id") {
        "minecraft:horse"
        | "minecraft:skeleton_horse"
        | "minecraft:zombie_horse"
        | "minecraft:donkey"
        | "minecraft:mule"
        | "minecraft:camel"
        | "minecraft:llama"
        | "minecraft:trader_llama" => {
            if !d.contains_key("SaddleItem") {
                return;
            }
            d.rename("SaddleItem", "saddle");
        }
        "minecraft:pig" | "minecraft:strider" => {
            let saddled = d.flag("Saddle");
            d.remove("Saddle");
            if !saddled {
                return;
            }
            d.set("saddle", compound!("id": "minecraft:saddle", "count": 1));
        }
        _ => return,
    }
    edit_map(d, "drop_chances", |chances| chances.set("saddle", 2.0f32));
}

fn equipment(d: &mut MapTag) {
    fn valid(v: &NbtValue) -> bool {
        v.as_map().is_some_and(|m| m.contains_key("id"))
    }
    let mut slots = MapTag::new();
    for (old, new) in [("body_armor_item", "body"), ("saddle", "saddle")] {
        if let Some(v) = d.remove(old).filter(valid) {
            slots.set(new, v);
        }
    }
    for (old, names) in SLOTS {
        if let Some(NbtValue::List(list)) = d.remove(old) {
            for (&name, value) in names.iter().zip(list) {
                if valid(&value) {
                    slots.set(name, value);
                }
            }
        }
    }
    if !slots.is_empty() {
        d.set("equipment", slots);
    }
}

fn tooltip(d: &mut MapTag) {
    let mut hidden = Vec::new();
    for (key, inner) in [
        ("minecraft:can_place_on", "predicates"),
        ("minecraft:can_break", "predicates"),
        ("minecraft:trim", ""),
        ("minecraft:unbreakable", ""),
        ("minecraft:dyed_color", "rgb"),
        ("minecraft:attribute_modifiers", "modifiers"),
        ("minecraft:enchantments", "levels"),
        ("minecraft:stored_enchantments", "levels"),
        ("minecraft:jukebox_playable", "song"),
    ] {
        if let Some(component) = d.map_mut(key) {
            if inner == "predicates" && !component.contains_key(inner) {
                continue;
            }
            if component.remove("show_in_tooltip").and_then(|v| v.as_i64()) == Some(0) {
                hidden.push(key);
            }
            if let Some(unwrapped) = component.remove(inner) {
                d.set(key, unwrapped);
            }
        }
    }
    let hide = d.remove("minecraft:hide_tooltip").is_some();
    if d.remove("minecraft:hide_additional_tooltip").is_some() {
        hidden.extend(
            ADDITIONAL_TOOLTIP
                .iter()
                .copied()
                .filter(|k| d.contains_key(*k)),
        );
    }
    if hide || !hidden.is_empty() {
        // Canvas uses HashSet iteration order with Java's string hash.
        let slots = match hidden.len() {
            0..=12 => 16,
            13..=24 => 32,
            _ => 64,
        };
        hidden.sort_by_key(|key| {
            let hash = key
                .bytes()
                .fold(0u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
            (hash ^ (hash >> 16)) & (slots - 1)
        });
        let list: Vec<_> = hidden.into_iter().map(NbtValue::from).collect();
        d.set(
            "minecraft:tooltip_display",
            compound!("hide_tooltip": hide, "hidden_components": list),
        );
    }
}

fn raids(root: &mut MapTag) {
    if let Some(d) = root.map_mut("data") {
        d.rename_all(&[
            ("Raids", "raids"),
            ("Tick", "tick"),
            ("NextAvailableID", "next_id"),
        ]);
        for raid in d.maps_mut("raids") {
            move_position(raid, ["CX", "CY", "CZ"], "center");
            raid.rename_all(&[
                ("Id", "id"),
                ("Started", "started"),
                ("Active", "active"),
                ("TicksActive", "ticks_active"),
                ("BadOmenLevel", "raid_omen_level"),
                ("GroupsSpawned", "groups_spawned"),
                ("PreRaidTicks", "cooldown_ticks"),
                ("PostRaidTicks", "post_raid_ticks"),
                ("TotalHealth", "total_health"),
                ("NumGroups", "group_count"),
                ("Status", "status"),
                ("HeroesOfTheVillage", "heroes_of_the_village"),
            ]);
        }
    }
}

fn move_position(d: &mut MapTag, keys: [&str; 3], dst: &str) {
    if keys.iter().all(|key| d.number(key).is_some()) {
        let pos = keys
            .map(|key| {
                let n = d.int(key, 0);
                d.remove(key);
                n
            })
            .to_vec();
        d.set(dst, pos);
    }
}

fn player_equipment(d: &mut MapTag) {
    let Some(items) = d.list_mut("Inventory") else {
        return;
    };
    let mut equipment = MapTag::new();
    items.retain_mut(|v| {
        let Some(item) = v.as_map_mut() else {
            return true;
        };
        let slot = match item.int("Slot", i32::MIN) {
            100 => "feet",
            101 => "legs",
            102 => "chest",
            103 => "head",
            -106 => "offhand",
            _ => return true,
        };
        item.remove("Slot");
        equipment.set(slot, std::mem::take(v));
        false
    });
    d.set("equipment", equipment);
}

fn respawn(root: &mut MapTag) {
    let keys = ["SpawnX", "SpawnY", "SpawnZ"];
    if keys.iter().all(|k| root.number(k).is_some()) {
        let mut respawn = take(
            root,
            &[
                ("SpawnAngle", "angle"),
                ("SpawnDimension", "dimension"),
                ("SpawnForced", "forced"),
            ],
        );
        let pos = keys
            .map(|k| {
                let n = root.int(k, 0);
                root.remove(k);
                n
            })
            .to_vec();
        respawn.set("pos", pos);
        root.set("respawn", respawn);
    }
    if root.map("enteredNetherPosition").is_some() {
        if let Some(NbtValue::Compound(pos)) = root.remove("enteredNetherPosition") {
            let new: Vec<NbtValue> = ["x", "y", "z"]
                .map(|k| pos.number(k).unwrap_or_default().into())
                .to_vec();
            root.set("entered_nether_pos", new);
        }
    }
}

const ADDITIONAL_TOOLTIP: &[&str] = &[
    "minecraft:banner_patterns",
    "minecraft:bees",
    "minecraft:block_entity_data",
    "minecraft:block_state",
    "minecraft:bundle_contents",
    "minecraft:charged_projectiles",
    "minecraft:container",
    "minecraft:container_loot",
    "minecraft:firework_explosion",
    "minecraft:fireworks",
    "minecraft:instrument",
    "minecraft:map_id",
    "minecraft:painting/variant",
    "minecraft:pot_decorations",
    "minecraft:potion_contents",
    "minecraft:tropical_fish/pattern",
    "minecraft:written_book_content",
];

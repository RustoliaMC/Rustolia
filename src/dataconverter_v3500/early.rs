use super::*;
use DataTypeId::*;

pub(super) fn register(r: &mut VersionRegistry) {
    register!(r, 3564 {
        0 Converter TileEntity["minecraft:sign"] => on_map!(d, { sign(d); });
        0 Converter TileEntity["minecraft:hanging_sign"] => on_map!(d, { sign(d); });
    });
    register!(r, 3565 {
        0 Converter SavedDataRandomSequences => on_map!(d, {
            if d.map("data").is_some() {
                if let Some(old) = d.remove("data") { d.set("data", compound!("sequences": old)); }
            }
        });
    });
    register!(r, 3566 {
        0 Converter SavedDataScoreboard => on_map!(d, {
            if let Some(slots) = d.map_mut("data").and_then(|m| m.map_mut("DisplaySlots")) {
                rename_keys(slots, |key| {
                    const SLOTS: [&str; 19] = ["list", "sidebar", "below_name", "sidebar.team.black",
                        "sidebar.team.dark_blue", "sidebar.team.dark_green", "sidebar.team.dark_aqua",
                        "sidebar.team.dark_red", "sidebar.team.dark_purple", "sidebar.team.gold",
                        "sidebar.team.gray", "sidebar.team.dark_gray", "sidebar.team.blue", "sidebar.team.green",
                        "sidebar.team.aqua", "sidebar.team.red", "sidebar.team.light_purple", "sidebar.team.yellow",
                        "sidebar.team.white"];
                    let index = key.strip_prefix("slot_")?.parse::<usize>().ok()?;
                    (key == format!("slot_{index}")).then_some(())?;
                    SLOTS.get(index).map(|s| (*s).to_owned())
                });
            }
        });
    });
    register!(r, 3568 {
        0 Converter TileEntity["minecraft:beacon"] => on_map!(d, {
            legacy_effect(d, "Primary", "primary_effect"); legacy_effect(d, "Secondary", "secondary_effect");
        });
        0 Converter Entity["minecraft:mooshroom"] => on_map!(d, {
            let mut effect = MapTag::new();
            if let Some(v) = d.remove("EffectId").and_then(|tag| effect_id(&tag)) { effect.set("id", v); }
            if let Some(v) = d.remove("EffectDuration") { effect.set("duration", v); }
            if !effect.is_empty() { d.set("stew_effects", vec![NbtValue::from(effect)]); }
        });
        0 Converter Entity["minecraft:arrow"] => on_map!(d, { effect_list(d, "CustomPotionEffects", "custom_potion_effects"); });
        0 Converter Entity["minecraft:area_effect_cloud"] => on_map!(d, { effect_list(d, "Effects", "effects"); });
        0 Converter Entity => on_map!(d, { effect_list(d, "ActiveEffects", "active_effects"); });
        0 Converter Player => on_map!(d, { effect_list(d, "ActiveEffects", "active_effects"); });
        0 Converter ItemStack => on_map!(d, { item_effects(d); });
    });
    register!(r, 3682 {
        0 Walker TileEntity["minecraft:crafter"] => on_map!(d, c, { c.field(TextComponent, d, "CustomName"); });
        0 Walker TileEntity["minecraft:crafter"] => ITEMS;
    });
    register!(r, 3683 {
        0 Converter Entity["minecraft:tnt"] => on_map!(d, { d.rename("Fuse", "fuse"); d.set("block_state", compound!("Name": "minecraft:tnt")); });
        0 Walker Entity["minecraft:tnt"] => on_map!(d, c, { c.field(BlockState, d, "block_state"); });
    });
    register!(r, 3685 {
        0 Converter Entity["minecraft:trident"] => on_map!(d, { d.rename("Trident", "item"); });
        0 Converter Entity["minecraft:arrow"] => on_map!(d, {
            let id = match d.get("Potion").and_then(NbtValue::as_str) {
                None | Some("minecraft:empty") => "minecraft:arrow",
                _ => "minecraft:tipped_arrow",
            };
            d.set("item", compound!("id": id, "Count": 1));
        });
        0 Converter Entity["minecraft:spectral_arrow"] => on_map!(d, { d.set("item", compound!("id": "minecraft:spectral_arrow", "Count": 1)); });
        0 Walker Entity["minecraft:trident"] => ARROW_BLOCK;
        0 Walker Entity["minecraft:trident"] => ARROW_ITEM;
        0 Walker Entity["minecraft:spectral_arrow"] => ARROW_BLOCK;
        0 Walker Entity["minecraft:spectral_arrow"] => ARROW_ITEM;
        0 Walker Entity["minecraft:arrow"] => ARROW_BLOCK;
        0 Walker Entity["minecraft:arrow"] => ARROW_ITEM;
    });
    register!(r, 3689 {
        0 Walker TileEntity["minecraft:trial_spawner"] => on_map!(d, c, { spawn_walk(d, c); });
    });
    register!(r, 3692 {
        0 Converter BlockName => |v, _| rename_id(v, GRASS);
        0 Converter BlockState => on_map!(d, { rename_string(d, "Name", |s| lookup(GRASS, s).map(str::to_owned)); });
        0 Converter FlatBlockState => |v, _| flat_block(v, GRASS);
        0 Converter ItemName => |v, _| rename_id(v, GRASS);
    });
    register!(r, 3799 {});
    register!(r, 3800 {
        0 Converter ItemName => |v, _| rename_id(v, &[("minecraft:scute", "minecraft:turtle_scute")]);
    });
    register!(r, 3803 {
        0 Converter ItemStack => on_map!(d, {
            if let Some(tag) = d.map_mut("tag") {
                for key in ["Enchantments", "StoredEnchantments"] {
                    for enchantment in tag.maps_mut(key) {
                        if namespaced(enchantment.str("id")) == "minecraft:sweeping" { enchantment.set("id", "minecraft:sweeping_edge"); }
                    }
                }
            }
        });
    });
    register!(r, 3807 {
        0 Walker TileEntity["minecraft:vault"] => on_map!(d, c, {
            c.path(ItemStack, d, &["config", "key_item"]);
            if let Some(server) = d.map_mut("server_data") { c.list(ItemStack, server, "items_to_eject"); }
            c.path(ItemStack, d, &["shared_data", "display_item"]);
        });
        1 Converter SavedDataMapData => on_map!(d, {
            if let Some(data) = d.map_mut("data") { for banner in data.maps_mut("banners") { flatten_pos(banner, "Pos"); } }
        });
    });
    register!(r, 3808 {
        0 Converter Entity["minecraft:horse"] => on_map!(d, { body_armor(d, "ArmorItem", true); });
        0 Walker Entity["minecraft:horse"] => SADDLE;
        1 Converter Entity["minecraft:llama"] => on_map!(d, { body_armor(d, "DecorItem", false); });
        1 Walker Entity["minecraft:llama"] => ITEMS;
        1 Walker Entity["minecraft:llama"] => SADDLE;
        2 Converter Entity["minecraft:trader_llama"] => on_map!(d, { body_armor(d, "DecorItem", false); });
        2 Walker Entity["minecraft:trader_llama"] => ITEMS;
        2 Walker Entity["minecraft:trader_llama"] => SADDLE;
    });
    register!(r, 3809 {
        0 Converter Entity["minecraft:llama"] => SLOT;
        0 Converter Entity["minecraft:trader_llama"] => SLOT;
        0 Converter Entity["minecraft:mule"] => SLOT;
        0 Converter Entity["minecraft:donkey"] => SLOT;
    });
    register!(r, 3812 {
        0 Converter Entity["minecraft:wolf"] => on_map!(d, {
            let mut doubled = false;
            for attr in d.maps_mut("Attributes") {
                if namespaced(attr.str("Name")) == "minecraft:generic.max_health" && attr.number("Base") == Some(20.0) {
                    attr.set("Base", 40.0); doubled = true;
                }
            }
            if doubled { d.set("Health", d.number("Health").unwrap_or_default() as f32 * 2.0); }
        });
    });
    register!(r, 3813 {
        0 Converter Entity["minecraft:bee"] => on_map!(d, { positions(d, &[("HivePos", "hive_pos"), ("FlowerPos", "flower_pos")]); });
        0 Converter Entity["minecraft:end_crystal"] => on_map!(d, { positions(d, &[("BeamTarget", "beam_target")]); });
        0 Converter Entity["minecraft:wandering_trader"] => on_map!(d, { positions(d, &[("WanderTarget", "wander_target")]); });
        0 Converter Entity["minecraft:witch"] => PATROL;
        0 Converter Entity["minecraft:ravager"] => PATROL;
        0 Converter Entity["minecraft:pillager"] => PATROL;
        0 Converter Entity["minecraft:illusioner"] => PATROL;
        0 Converter Entity["minecraft:evoker"] => PATROL;
        0 Converter Entity["minecraft:vindicator"] => PATROL;
        0 Converter Entity => on_map!(d, { positions(d, &[("Leash", "leash")]); });
        0 Converter TileEntity["minecraft:beehive"] => on_map!(d, { positions(d, &[("FlowerPos", "flower_pos")]); });
        0 Converter TileEntity["minecraft:end_gateway"] => on_map!(d, { positions(d, &[("ExitPortal", "exit_portal")]); });
        0 Converter SavedDataMapData => on_map!(d, {
            if let Some(data) = d.map_mut("data") {
                for frame in data.maps_mut("frames") {
                    flatten_pos(frame, "Pos");
                    frame.rename_all(&[("Pos", "pos"), ("Rotation", "rotation"), ("EntityId", "entity_id")]);
                }
                for banner in data.maps_mut("banners") {
                    banner.rename_all(&[("Pos", "pos"), ("Color", "color"), ("Name", "name")]);
                }
            }
        });
        0 Converter ItemStack["minecraft:compass"] => on_map!(d, { if let Some(tag) = d.map_mut("tag") { flatten_pos(tag, "LodestonePos"); } });
        0 Walker SavedDataMapData => on_map!(d, c, { if let Some(data) = d.map_mut("data") { c.list_path(TextComponent, data, "banners", &["name"]); } });
    });
    register!(r, 3814 {
        0 Converter Entity => OLD_ATTRIBUTES;
        0 Converter Player => OLD_ATTRIBUTES;
        0 Converter ItemStack => on_map!(d, { if let Some(tag) = d.map_mut("tag") { old_attributes(tag, "AttributeModifiers", "AttributeName"); } });
    });
    register!(r, 3816 {});
}

type Op = fn(&mut NbtValue, Context<'_>);
const GRASS: &[(&str, &str)] = &[("minecraft:grass", "minecraft:short_grass")];
const ARROW_BLOCK: Op = on_map!(d, c, {
    c.field(BlockState, d, "inBlockState");
});
const ARROW_ITEM: Op = on_map!(d, c, {
    c.field(ItemStack, d, "item");
});
const SADDLE: Op = on_map!(d, c, {
    c.field(ItemStack, d, "SaddleItem");
});
pub(super) const ITEMS: Op = on_map!(d, c, {
    c.list(ItemStack, d, "Items");
});
const SLOT: Op = on_map!(d, {
    for i in d.maps_mut("Items") {
        i.set("Slot", i.int("Slot", 2).wrapping_sub(2) as i8);
    }
});
const PATROL: Op = on_map!(d, {
    positions(d, &[("PatrolTarget", "patrol_target")]);
});
const OLD_ATTRIBUTES: Op = on_map!(d, {
    old_attributes(d, "Attributes", "Name");
});

pub(super) fn rename_id(v: &mut NbtValue, table: &[(&str, &str)]) {
    if let Some(next) = v.as_str().and_then(|s| lookup(table, s)) {
        *v = next.into();
    }
}

pub(super) fn flat_block(v: &mut NbtValue, table: &[(&str, &str)]) {
    if let Some(s) = v.as_str() {
        let split = s.find(['[', '{']).unwrap_or(s.len());
        if let Some(next) = lookup(table, &s[..split]) {
            *v = format!("{next}{}", &s[split..]).into();
        }
    }
}

fn sign(d: &mut MapTag) {
    for field in ["front_text", "back_text"] {
        let Some(t) = d.map_mut(field) else {
            continue;
        };
        if t.flag("_filtered_correct") {
            t.remove("_filtered_correct");
            continue;
        }
        let messages = t.list("messages");
        let filtered = t.list("filtered_messages");
        if filtered.is_empty() {
            continue;
        }
        let new: Vec<_> = filtered
            .iter()
            .enumerate()
            .map(|(i, f)| {
                if f.as_str() == Some(text::EMPTY) {
                    messages
                        .get(i)
                        .cloned()
                        .unwrap_or_else(|| text::EMPTY.into())
                } else {
                    f.clone()
                }
            })
            .collect();
        if new.iter().all(|s| s.as_str() == Some(text::EMPTY)) {
            t.remove("filtered_messages");
        } else {
            t.set("filtered_messages", new);
        }
    }
    for i in 1..=4 {
        d.remove(&format!("Text{i}"));
        d.remove(&format!("FilteredText{i}"));
    }
    d.remove("Color");
    d.remove("GlowingText");
}

fn effect_id(tag: &NbtValue) -> Option<String> {
    const IDS: [&str; 34] = [
        "",
        "speed",
        "slowness",
        "haste",
        "mining_fatigue",
        "strength",
        "instant_health",
        "instant_damage",
        "jump_boost",
        "nausea",
        "regeneration",
        "resistance",
        "fire_resistance",
        "water_breathing",
        "invisibility",
        "blindness",
        "night_vision",
        "hunger",
        "weakness",
        "poison",
        "wither",
        "health_boost",
        "absorption",
        "saturation",
        "glowing",
        "levitation",
        "luck",
        "unluck",
        "slow_falling",
        "conduit_power",
        "dolphins_grace",
        "bad_omen",
        "hero_of_the_village",
        "darkness",
    ];
    let index = tag.as_i64()? as i32;
    let name = IDS.get(usize::try_from(index).ok()?)?;
    (!name.is_empty()).then(|| format!("minecraft:{name}"))
}

fn legacy_effect(d: &mut MapTag, old: &str, new: &str) {
    if let Some(id) = d.remove(old).and_then(|v| effect_id(&v)) {
        d.set(new, id);
    }
}

fn effect_list(d: &mut MapTag, old: &str, new: &str) {
    if d.list_mut(old).is_none() {
        return;
    }
    for effect in d.maps_mut(old) {
        let mut next = Some(effect);
        while let Some(e) = next {
            legacy_effect(e, "Id", "id");
            e.rename_all(&[
                ("Ambient", "ambient"),
                ("Amplifier", "amplifier"),
                ("Duration", "duration"),
                ("ShowParticles", "show_particles"),
                ("ShowIcon", "show_icon"),
                ("FactorCalculationData", "factor_calculation_data"),
                ("HiddenEffect", "hidden_effect"),
            ]);
            next = e.map_mut("hidden_effect");
        }
    }
    d.rename(old, new);
}

fn item_effects(d: &mut MapTag) {
    let id = d.str("id").to_owned();
    let Some(tag) = d.map_mut("tag") else {
        return;
    };
    match id.as_str() {
        "minecraft:suspicious_stew" => {
            tag.rename("Effects", "effects");
            for effect in tag.maps_mut("effects") {
                legacy_effect(effect, "EffectId", "id");
                effect.rename("EffectDuration", "duration");
            }
        }
        "minecraft:potion"
        | "minecraft:splash_potion"
        | "minecraft:lingering_potion"
        | "minecraft:tipped_arrow" => {
            effect_list(tag, "CustomPotionEffects", "custom_potion_effects")
        }
        _ => {}
    }
}

pub(super) fn spawn_walk(d: &mut MapTag, c: Context<'_>) {
    c.list_path(Entity, d, "spawn_potentials", &["data", "entity"]);
    c.path(Entity, d, &["spawn_data", "entity"]);
}

pub(super) fn flatten_pos(d: &mut MapTag, key: &str) {
    if let Some(pos) = d.map(key) {
        if ["X", "Y", "Z"].iter().all(|k| pos.number(k).is_some()) {
            d.set(key, ["X", "Y", "Z"].map(|k| pos.int(k, 0)).to_vec());
        }
    }
}

fn positions(d: &mut MapTag, pairs: &[(&str, &str)]) {
    for (old, new) in pairs {
        flatten_pos(d, old);
        d.rename(old, new);
    }
}

fn body_armor(d: &mut MapTag, field: &str, clear: bool) {
    if d.map(field).is_none() {
        return;
    }
    d.rename(field, "body_armor_item");
    d.set("body_armor_drop_chance", 2.0f32);
    if clear {
        if let Some(slot) = d.list_mut("ArmorItems").and_then(|l| l.get_mut(2)) {
            if slot.as_map().is_some() {
                *slot = MapTag::new().into();
            }
        }
        if let Some(slot @ NbtValue::Float(_)) =
            d.list_mut("ArmorDropChances").and_then(|l| l.get_mut(2))
        {
            *slot = 0.085f32.into();
        }
    }
}

fn old_attributes(d: &mut MapTag, list: &str, field: &str) {
    for attr in d.maps_mut(list) {
        if attr.str(field) == "minecraft:horse.jump_strength" {
            attr.set(field, "minecraft:generic.jump_strength");
        }
    }
}

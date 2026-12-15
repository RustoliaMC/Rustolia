use super::registry::Rule;
mod tables;

use super::{
    Dynamic as D, Options, Target, components,
    nbt::{dye, namespaced},
    text, uuid,
};
use tables::*;

pub(super) fn apply(rule: Rule, _: Target, tag: &mut D, options: &Options<'_>) {
    let id = tag.str("id").to_owned();
    let id = namespaced(&id);
    match rule {
        Rule::EntitySpawnerItemVariantComponentFix => components::spawner_variant(tag, &id),
        Rule::ExplorerMapItemFix if id == "minecraft:filled_map" => explorer_map(tag),
        Rule::FilteredBooksFix
            if matches!(
                id.as_ref(),
                "minecraft:writable_book" | "minecraft:written_book"
            ) =>
        {
            tag.update("tag", |tag| {
                tag.remove_fields(&["filtered_title", "filtered_pages"])
            });
        }
        Rule::GoatHornIdFix if id == "minecraft:goat_horn" => tag.update("tag", |data| {
            let names = [
                "ponder", "sing", "seek", "feel", "admire", "call", "yearn", "dream",
            ];
            let sound = names
                .get(data.int("SoundVariant", 0) as usize)
                .unwrap_or(&"ponder");
            data.remove("SoundVariant");
            data.set(
                "instrument",
                D::string(format!("minecraft:{sound}_goat_horn")),
            );
        }),
        Rule::ItemBannerColorFix if id == "minecraft:banner" => {
            if let Some(base) = tag
                .get("tag")
                .and_then(|v| v.get("BlockEntityTag"))
                .and_then(|v| v.get("Base"))
                .and_then(D::as_i32)
            {
                // Canvas calls remove on a discarded immutable Dynamic.
                tag.set("Damage", D::Short((base & 15) as i16));
                tag.update("tag", |data| {
                    data.update("BlockEntityTag", |block| {
                        block.set("id", D::string("minecraft:banner"));
                    })
                });
            }
        }
        Rule::ItemCustomNameToComponentFix => tag.update("tag", |tag| {
            tag.update("display", |display| display.update("Name", plain_text))
        }),
        Rule::ItemIdFix => tag.update("id", |value| {
            if let Some(id) = value.as_i32() {
                *value = D::string(lookup(ITEM_IDS, id).unwrap_or("minecraft:air"));
            } else if let Some(id) = value.as_str() {
                *value = D::string(namespaced(id));
            }
        }),
        Rule::ItemLoreFix => tag.update("tag", |tag| {
            tag.update("display", |display| {
                display.update("Lore", |lore| lore.each(plain_text))
            })
        }),
        Rule::ItemPotionFix if id == "minecraft:potion" => potion(tag),
        Rule::ItemRenameFix => {
            if let (Some(rename), Some(id)) = (options.rename, tag.as_str()) {
                *tag = D::string(rename(&namespaced(id)));
            }
        }
        Rule::ItemShulkerBoxColorFix if id == "minecraft:shulker_box" => {
            if let Some(data) = tag
                .get("tag")
                .and_then(|v| v.get("BlockEntityTag"))
                .filter(|v| v.as_map().is_some())
            {
                // Canvas calls remove on a discarded immutable Dynamic.
                let color = data.int("Color", 0).rem_euclid(16);
                let color = if color == 8 { "silver" } else { dye(color) };
                tag.set("id", D::string(format!("minecraft:{color}_shulker_box")));
                tag.update("tag", |data| {
                    data.update("BlockEntityTag", |block| {
                        block.set("id", D::string("minecraft:shulker_box"));
                    })
                });
            }
        }
        Rule::ItemSpawnEggFix if id == "minecraft:spawn_egg" => spawn_egg(tag),
        Rule::ItemStackComponentizationFix => components::componentize(tag),
        Rule::ItemStackCustomNameToOverrideComponentFix => override_name(tag, &id),
        Rule::ItemStackEnchantmentNamesFix => tag.update("tag", |data| {
            let convert = |entry: &mut D| {
                entry.set(
                    "id",
                    D::string(lookup(ENCHANTMENTS, entry.int("id", 0)).unwrap_or("null")),
                )
            };
            if data.get("ench").and_then(D::as_list).is_some() {
                data.rename("ench", "Enchantments");
                data.update("Enchantments", |list| list.each(convert));
            }
            data.update("StoredEnchantments", |list| list.each(convert));
        }),
        Rule::ItemStackMapIdFix if id == "minecraft:filled_map" => {
            let damage = tag.int("Damage", 0);
            if let Some(data) = ensure_map(tag, "tag")
                && data.get("map").is_none()
            {
                data.set("map", D::Int(damage));
            }
        }
        Rule::ItemStackSpawnEggFix
            if options.choice.map_or(
                matches!(
                    id.as_ref(),
                    "minecraft:spawn_egg" | "minecraft:pig_spawn_egg"
                ),
                |choice| id == choice,
            ) =>
        {
            if let Some(entity) = tag
                .get("tag")
                .and_then(|tag| tag.get("EntityTag"))
                .and_then(|entity| entity.get("id"))
                .and_then(D::as_str)
            {
                tag.set(
                    "id",
                    D::string(
                        lookup(SPAWN_EGGS, namespaced(entity).as_ref())
                            .unwrap_or("minecraft:pig_spawn_egg"),
                    ),
                );
            }
        }
        Rule::ItemStackTagFix | Rule::ItemStackTagRemainderFix
            if options.item_filter.is_some_and(|filter| {
                tag.get("id").and_then(D::as_str).is_some() && filter(&id)
            }) =>
        {
            if let Some(fix) = options.rewrite {
                tag.update("tag", fix);
            }
        }
        Rule::ItemStackTheFlatteningFix if tag.get("id").and_then(D::as_str).is_some() => {
            let damage = tag.int("Damage", 0);
            if let Some(name) = lookup(FLATTENED, format!("{id}.{damage}").as_str())
                .or_else(|| lookup(FLATTENED, format!("{id}.0").as_str()))
            {
                tag.set("id", D::string(name));
            }
            if DAMAGE_IDS.contains(&id.as_ref())
                && let Some(data) = ensure_map(tag, "tag")
                && damage != 0
            {
                data.set("Damage", D::Int(damage));
            }
            tag.remove("Damage");
        }
        Rule::ItemStackUUIDFix => tag.update("tag", |data| {
            data.update("AttributeModifiers", |modifiers| {
                if modifiers.as_list().is_none() {
                    *modifiers = D::List(Vec::new());
                }
                modifiers.each(|modifier| uuid::pair(modifier, "UUID", "UUID"));
            });
            if id == "minecraft:player_head" {
                data.update("SkullOwner", |owner| uuid::string(owner, "Id", "Id"));
            }
        }),
        Rule::ItemWaterPotionFix if is_potion_holder(&id) => {
            if let Some(data) = ensure_map(tag, "tag")
                && data.get("Potion").and_then(D::as_str).is_none()
            {
                data.set("Potion", D::string("minecraft:water"));
            }
        }
        _ => {}
    }
}

pub(super) fn is_potion_holder(id: &str) -> bool {
    matches!(
        id,
        "minecraft:potion"
            | "minecraft:splash_potion"
            | "minecraft:lingering_potion"
            | "minecraft:tipped_arrow"
    )
}

pub(super) fn ensure_map<'a>(tag: &'a mut D, key: &str) -> Option<&'a mut D> {
    if tag.get(key).and_then(D::as_map).is_none() {
        tag.set(key, D::empty_map());
    }
    tag.get_mut(key)
}

fn plain_text(value: &mut D) {
    if let Some(s) = value.as_str() {
        *value = D::string(format!("{{\"text\":{}}}", text::quote(s)));
    }
}

fn lookup<K: Ord + Copy>(table: &[(K, &'static str)], key: K) -> Option<&'static str> {
    table
        .binary_search_by_key(&key, |&(k, _)| k)
        .ok()
        .map(|i| table[i].1)
}

fn potion(tag: &mut D) {
    let damage = tag.int("Damage", 0) as i16;
    let Some(data) = tag.get_mut("tag").filter(|value| value.as_map().is_some()) else {
        return;
    };
    let add = data.get("Potion").and_then(D::as_str).is_none();
    if add {
        let potion = lookup(POTIONS, i32::from(damage & 127)).unwrap_or("minecraft:water");
        data.set("Potion", D::string(potion));
        if damage & 16384 != 0 {
            tag.set("id", D::string("minecraft:splash_potion"));
        }
    }
    if damage != 0 {
        tag.set("Damage", D::Short(0));
    }
}

fn spawn_egg(tag: &mut D) {
    let damage = tag.int("Damage", 0) as i16;
    if let Some(name) = lookup(SPAWN_ENTITIES, i32::from(damage & 255))
        && let Some(data) = ensure_map(tag, "tag").and_then(|data| ensure_map(data, "EntityTag"))
    {
        data.set("id", D::string(name));
    }
    if damage != 0 {
        tag.set("Damage", D::Short(0));
    }
}

fn explorer_map(tag: &mut D) {
    let Some(data) = tag.get_mut("components") else {
        return;
    };
    let Some(decoration) = data
        .get("minecraft:map_decorations")
        .and_then(|d| d.get("+"))
    else {
        return;
    };
    let name = namespaced(decoration.str("type"));
    let Some((_, item, legacy)) = EXPLORER_MAPS.iter().find(|(key, _, _)| name == *key) else {
        return;
    };
    if data
        .get("minecraft:item_name")
        .and_then(D::as_map)
        .is_some_and(|map| {
            map.len() == 1 && map.get("translate").and_then(D::as_str) == Some(*legacy)
        })
    {
        data.remove("minecraft:item_name");
    }
    tag.set("id", D::string(*item));
}

fn override_name(tag: &mut D, id: &str) {
    tag.update("components", |components| {
        let Some(key) = text::parse_json(components.str("minecraft:custom_name"), true) else {
            return;
        };
        let translate = key.str("translate");
        if (id == "minecraft:white_banner" && translate == "block.minecraft.ominous_banner")
            || (id == "minecraft:filled_map"
                && EXPLORER_MAPS
                    .iter()
                    .any(|(_, _, legacy)| translate == *legacy))
        {
            components.rename("minecraft:custom_name", "minecraft:item_name");
        }
    });
}

const EXPLORER_MAPS: &[(&str, &str, &str)] = &[
    (
        "minecraft:mansion",
        "minecraft:woodland_explorer_map",
        "filled_map.mansion",
    ),
    (
        "minecraft:monument",
        "minecraft:ocean_explorer_map",
        "filled_map.monument",
    ),
    (
        "minecraft:trial_chambers",
        "minecraft:trial_explorer_map",
        "filled_map.trial_chambers",
    ),
    (
        "minecraft:jungle_temple",
        "minecraft:jungle_explorer_map",
        "filled_map.explorer_jungle",
    ),
    (
        "minecraft:swamp_hut",
        "minecraft:swamp_explorer_map",
        "filled_map.explorer_swamp",
    ),
    (
        "minecraft:village_desert",
        "minecraft:desert_village_map",
        "filled_map.village_desert",
    ),
    (
        "minecraft:village_plains",
        "minecraft:plains_village_map",
        "filled_map.village_plains",
    ),
    (
        "minecraft:village_savanna",
        "minecraft:savanna_village_map",
        "filled_map.village_savanna",
    ),
    (
        "minecraft:village_snowy",
        "minecraft:snowy_village_map",
        "filled_map.village_snowy",
    ),
    (
        "minecraft:village_taiga",
        "minecraft:taiga_village_map",
        "filled_map.village_taiga",
    ),
    (
        "minecraft:red_x",
        "minecraft:buried_treasure_map",
        "filled_map.buried_treasure",
    ),
];

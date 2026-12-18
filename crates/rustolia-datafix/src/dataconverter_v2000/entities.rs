use super::{MapTag, Tag, ir::Fields, names::*};

fn uuid(most: i64, least: i64) -> Tag {
    Tag::IntArray(vec![
        (most >> 32) as i32,
        most as i32,
        (least >> 32) as i32,
        least as i32,
    ])
}

fn read_pair(data: &MapTag, most: &str, least: &str) -> Option<Tag> {
    let (most, least) = (data.long(most), data.long(least));
    (most != 0 || least != 0).then(|| uuid(most, least))
}

fn replace_pair(data: &mut MapTag, prefix: &str, key: &str) {
    let most = format!("{prefix}Most");
    let least = format!("{prefix}Least");
    if let Some(value) = read_pair(data, &most, &least) {
        data.remove(&most);
        data.remove(&least);
        data.put(key, value);
    }
}

fn replace_ml(data: &mut MapTag, from: &str, to: &str) {
    let old = data.remove(from);
    if let Some(value) = old
        .as_ref()
        .and_then(Tag::as_map)
        .and_then(|old| read_pair(old, "M", "L"))
    {
        data.put(to, value);
    }
}

fn parse_uuid(value: &str) -> Option<Tag> {
    let mut parts = value.split('-');
    let mut numbers = [0; 5];
    for item in &mut numbers {
        *item = u64::from_str_radix(parts.next()?, 16).ok()?;
    }
    if parts.next().is_some() || value.len() > 36 {
        return None;
    }
    let [a, b, c, d, e] = numbers;
    let high = (a << 32) | ((b & 0xffff) << 16) | (c & 0xffff);
    let low = (d << 48) | (e & 0xffff_ffff_ffff);
    Some(uuid(high as i64, low as i64))
}

fn replace_string(data: &mut MapTag, from: &str, to: &str) {
    if let Some(value) = data.str(from).and_then(parse_uuid) {
        data.remove(from);
        data.put(to, value);
    }
}

pub(super) fn throwable_owner(data: &mut MapTag) {
    projectile_owner(data, Some("owner"), "M", "L");
}

pub(super) fn llama_spit_owner(data: &mut MapTag) {
    projectile_owner(data, Some("Owner"), "OwnerUUIDMost", "OwnerUUIDLeast");
}

pub(super) fn arrow_owner(data: &mut MapTag) {
    projectile_owner(data, None, "OwnerUUIDMost", "OwnerUUIDLeast");
}

fn projectile_owner(data: &mut MapTag, field: Option<&str>, most: &str, least: &str) {
    let (m, l) = if let Some(field) = field {
        let owner = data.remove(field);
        let Some(owner) = owner.as_ref().and_then(Tag::as_map) else {
            return;
        };
        (owner.long(most), owner.long(least))
    } else {
        let bits = (data.long(most), data.long(least));
        data.remove(most);
        data.remove(least);
        bits
    };
    if m != 0 && l != 0 {
        data.put("OwnerUUID", uuid(m, l));
    }
}

fn living(data: &mut MapTag) {
    for attribute in data.maps("Attributes") {
        for modifier in attribute.maps("Modifiers") {
            replace_pair(modifier, "UUID", "UUID");
        }
    }
}

fn mob(data: &mut MapTag) {
    living(data);
    if let Some(leash) = data.map_mut("Leash") {
        replace_pair(leash, "UUID", "UUID");
    }
}

fn animal(data: &mut MapTag) {
    mob(data);
    replace_pair(data, "LoveCause", "LoveCause");
}

pub(super) fn entity_uuid(data: &mut MapTag) {
    replace_pair(data, "UUID", "UUID");
    let id = data.str("id").unwrap_or_default().to_owned();
    if ABSTRACT_HORSES.contains(&id.as_str()) || TAMEABLE_ANIMALS.contains(&id.as_str()) {
        animal(data);
        replace_string(data, "OwnerUUID", "Owner");
    } else if ANIMALS.contains(&id.as_str()) {
        animal(data);
    } else if MOBS.contains(&id.as_str()) {
        mob(data);
    } else if LIVING_ENTITIES.contains(&id.as_str()) {
        living(data);
    }
    if PROJECTILES.contains(&id.as_str()) {
        data.rename("OwnerUUID", "Owner");
    }
    match id.as_str() {
        "minecraft:bee" | "minecraft:zombified_piglin" => replace_string(data, "HurtBy", "HurtBy"),
        "minecraft:fox" => replace_list(data, "TrustedUUIDs", "Trusted", "M", "L"),
        "minecraft:item" => {
            replace_ml(data, "Owner", "Owner");
            replace_ml(data, "Thrower", "Thrower");
        }
        "minecraft:shulker_bullet" => {
            replace_ml(data, "Owner", "Owner");
            replace_ml(data, "Target", "Target");
        }
        "minecraft:area_effect_cloud" | "minecraft:evoker_fangs" => {
            replace_pair(data, "OwnerUUID", "Owner")
        }
        "minecraft:zombie_villager" => replace_pair(data, "ConversionPlayer", "ConversionPlayer"),
        "minecraft:piglin" => {
            if let Some(angry_at) = data
                .map_mut("Brain")
                .and_then(|brain| brain.map_mut("memories"))
                .and_then(|memories| memories.map_mut("minecraft:angry_at"))
            {
                replace_string(angry_at, "value", "value");
            }
        }
        _ => {}
    }
}

fn replace_list(data: &mut MapTag, from: &str, to: &str, most: &str, least: &str) {
    if let Some(list) = data.list(from) {
        let converted = list
            .iter()
            .filter_map(Tag::as_map)
            .filter_map(|data| read_pair(data, most, least))
            .collect();
        data.remove(from);
        data.put(to, Tag::List(converted));
    }
}

pub(super) fn gossip_uuid(data: &mut MapTag) {
    for gossip in data.maps("Gossips") {
        replace_pair(gossip, "Target", "Target");
    }
}

pub(super) fn conduit_uuid(data: &mut MapTag) {
    replace_ml(data, "target_uuid", "Target");
}

pub(super) fn skull_uuid(data: &mut MapTag) {
    if let Some(owner) = data.map_mut("Owner") {
        replace_string(owner, "Id", "Id");
        data.rename("Owner", "SkullOwner");
    }
}

pub(super) fn player_uuid(data: &mut MapTag) {
    if let Some(vehicle) = data.map_mut("RootVehicle") {
        replace_pair(vehicle, "Attach", "Attach");
    }
    living(data);
    replace_pair(data, "UUID", "UUID");
}

pub(super) fn level_uuid(data: &mut MapTag) {
    replace_string(data, "WanderingTraderId", "WanderingTraderId");
    if let Some(dimensions) = data.map_mut("DimensionData") {
        for dragon in dimensions
            .values_mut()
            .filter_map(Tag::as_map_mut)
            .filter_map(|dim| dim.map_mut("DragonFight"))
        {
            replace_pair(dragon, "DragonUUID", "Dragon");
        }
    }
    if let Some(events) = data.map_mut("CustomBossEvents") {
        for event in events.values_mut().filter_map(Tag::as_map_mut) {
            replace_list(event, "Players", "Players", "M", "L");
        }
    }
}

pub(super) fn raids_uuid(data: &mut MapTag) {
    if let Some(data) = data.map_mut("data") {
        for (index, raid) in data.maps("Raids").enumerate() {
            let key = "HeroesOfTheVillage";
            if let Some(heroes) = raid.list(key) {
                // Canvas indexes the old hero list with the raid index.
                let converted = heroes
                    .get(index)
                    .and_then(Tag::as_map)
                    .and_then(|hero| read_pair(hero, "UUIDMost", "UUIDLeast"))
                    .map_or_else(Vec::new, |hero| vec![hero; heroes.len()]);
                raid.put(key, Tag::List(converted));
            }
        }
    }
}

pub(super) fn item_uuid(data: &mut MapTag) {
    let player_head = data.str("id") == Some("minecraft:player_head");
    if let Some(tag) = data.map_mut("tag") {
        for attribute in tag.maps("AttributeModifiers") {
            replace_pair(attribute, "UUID", "UUID");
        }
        if player_head && let Some(owner) = tag.map_mut("SkullOwner") {
            replace_string(owner, "Id", "Id");
        }
    }
}

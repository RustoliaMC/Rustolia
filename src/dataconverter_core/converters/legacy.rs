//! The pre-flattening numeric registries and 1.13 item and entity migrations.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

use super::super::{
    DataKind, MCTypeRegistry, Result,
    hooks::correct_namespace,
    types::{MapType, Value, from_nbt},
    versions::{V17W47A, encode_version},
};
use crate::nbt::{Tag, snbt};

pub(crate) fn pairs(table: &'static str) -> impl Iterator<Item = (&'static str, &'static str)> {
    table.lines().filter_map(|row| row.split_once('\t'))
}

macro_rules! table {
    ($name:literal) => {
        include_str!(concat!("tables/", $name, ".tsv"))
    };
}
pub(crate) use table;

static ITEMS: LazyLock<HashMap<i32, &str>> = LazyLock::new(|| indexed(table!("item_ids")));
static POTIONS: LazyLock<HashMap<i32, &str>> = LazyLock::new(|| indexed(table!("potions")));
static SPAWN_IDS: LazyLock<HashMap<i32, &str>> = LazyLock::new(|| indexed(table!("spawn_ids")));
static BLOCK_IDS: LazyLock<HashMap<&str, i32>> = LazyLock::new(|| {
    pairs(table!("block_ids"))
        .filter_map(|(name, id)| Some((name, id.parse().ok()?)))
        .collect()
});
static FLAT_ITEMS: LazyLock<HashMap<&str, &str>> =
    LazyLock::new(|| pairs(table!("flat_items")).collect());
static SPAWN_EGGS: LazyLock<HashMap<&str, &str>> =
    LazyLock::new(|| pairs(table!("spawn_eggs")).collect());

fn indexed(table: &'static str) -> HashMap<i32, &'static str> {
    pairs(table)
        .filter_map(|(id, name)| Some((id.parse().ok()?, name)))
        .collect()
}

pub fn item_name(id: i32) -> Option<&'static str> {
    ITEMS.get(&id).copied()
}
pub fn potion_name(id: i16) -> Option<&'static str> {
    POTIONS.get(&i32::from(id & 127)).copied()
}
pub fn spawn_name(id: i16) -> Option<&'static str> {
    SPAWN_IDS.get(&i32::from(id & 255)).copied()
}
pub fn block_id(name: &str) -> i32 {
    BLOCK_IDS.get(name).copied().unwrap_or_default()
}

pub fn parse_state(text: &str) -> Option<MapType> {
    match from_nbt(&Tag::Compound(snbt::compound(text).ok()?)).ok()? {
        Value::Map(map) => Some(map),
        _ => None,
    }
}

struct Blocks {
    by_id: Vec<Option<Arc<MapType>>>,
    by_name: HashMap<String, usize>,
    by_state: HashMap<String, Vec<(MapType, usize)>>,
}

static BLOCKS: LazyLock<Blocks> = LazyLock::new(|| {
    let mut blocks = Blocks {
        by_id: vec![None; 4096],
        by_name: HashMap::new(),
        by_state: HashMap::new(),
    };
    let mut defaults = vec![None; 256];
    let mut interned = HashMap::<&str, Arc<MapType>>::new();
    for row in table!("block_states").lines() {
        let mut entries = row.split('\t');
        let Some(id) = entries
            .next()
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|&id| id < 4096)
        else {
            continue;
        };
        let Some(flat) = entries.next() else {
            continue;
        };
        let state = match interned.get(flat) {
            Some(state) => state.clone(),
            None => {
                let Some(state) = parse_state(flat) else {
                    continue;
                };
                let state = Arc::new(state);
                interned.insert(flat, state.clone());
                state
            }
        };
        defaults[id >> 4].get_or_insert_with(|| state.clone());
        blocks.by_id[id] = Some(state);
        for old in entries.filter_map(parse_state) {
            if let Some(name) = old.string("Name") {
                blocks.by_name.entry(name.clone()).or_insert(id);
                blocks.by_state.entry(name).or_default().push((old, id));
            }
        }
    }
    for (id, flat) in blocks.by_id.iter_mut().enumerate() {
        if flat.is_none() {
            *flat = defaults[id >> 4].clone();
        }
    }
    blocks
});

pub fn block_state(name: &str, properties: &[(&str, &str)]) -> MapType {
    let mut state = MapType::new();
    state.insert("Name", name.into());
    if !properties.is_empty() {
        state.insert(
            "Properties",
            Value::Map(
                properties
                    .iter()
                    .map(|&(key, value)| (key, value.into()))
                    .collect(),
            ),
        );
    }
    state
}

pub fn block_state_for_id(id: i32) -> MapType {
    usize::try_from(id)
        .ok()
        .and_then(|id| BLOCKS.by_id.get(id))
        .and_then(Option::as_deref)
        .or_else(|| BLOCKS.by_id.first().and_then(Option::as_deref))
        .cloned()
        .unwrap_or_else(|| block_state("minecraft:air", &[]))
}

pub fn block_name_for_id(id: i32) -> String {
    block_state_for_id(id)
        .string("Name")
        .unwrap_or_else(|| "minecraft:air".into())
}

pub fn flatten_block_name(old: &str) -> String {
    BLOCKS
        .by_name
        .get(old)
        .map_or_else(|| old.into(), |&id| block_name_for_id(id as i32))
}

pub fn flatten_block_state(old: &MapType) -> MapType {
    old.string("Name")
        .and_then(|name| {
            BLOCKS
                .by_state
                .get(&name)?
                .iter()
                .find(|(candidate, _)| candidate == old)
                .map(|(_, id)| block_state_for_id(*id as i32))
        })
        .unwrap_or_else(|| old.clone())
}

pub fn flatten_item_name(old: &str, damage: i32) -> Option<&'static str> {
    FLAT_ITEMS
        .get(format!("{old}.{damage}").as_str())
        .or_else(|| FLAT_ITEMS.get(format!("{old}.0").as_str()))
        .copied()
}

pub fn flatten_item_stack(map: &mut MapType) {
    let Some(id) = map.string("id") else {
        return;
    };
    let damage = map.integer("Damage").unwrap_or_default();
    map.remove("Damage");
    if let Some(replacement) = flatten_item_name(&id, damage) {
        map.insert("id", replacement.into());
    }
    if damage != 0 && table!("damageable").lines().any(|item| item == id) {
        if map.map("tag").is_none() {
            map.insert("tag", Value::Map(MapType::new()));
        }
        if let Some(tag) = map.map_mut("tag") {
            tag.insert("Damage", Value::Int(damage));
        }
    }
}

pub fn flatten_spawn_egg(map: &mut MapType) {
    if let Some(entity) = map
        .map("tag")
        .and_then(|tag| tag.map("EntityTag"))
        .and_then(|entity| entity.string("id"))
    {
        let egg = SPAWN_EGGS
            .get(entity.as_str())
            .copied()
            .unwrap_or("minecraft:pig_spawn_egg");
        map.insert("id", egg.into());
    }
}

pub fn replace_hidden_component(components: &mut MapType, from: &str, to: &[&str]) {
    let Some(hidden) = components
        .map_mut("minecraft:tooltip_display")
        .and_then(|display| display.list_mut("hidden_components"))
    else {
        return;
    };
    let is_id = |value: &Value, target: &str| {
        value
            .as_string()
            .is_some_and(|value| correct_namespace(&value) == target)
    };
    let Some(mut index) = hidden.iter().position(|value| is_id(value, from)) else {
        return;
    };
    hidden.retain(|value| !is_id(value, from));
    for &id in to {
        if !hidden.iter().any(|value| is_id(value, id)) {
            hidden.insert(index, id.into());
            index += 1;
        }
    }
}

fn legacy_block(map: &MapType, key: &str) -> i32 {
    map.integer(key)
        .or_else(|| map.string(key).map(|name| block_id(&name)))
        .unwrap_or_default()
}

pub fn flatten_entity_fields(map: &mut MapType, id_key: &str, data_key: &str, state_key: &str) {
    let id = legacy_block(map, id_key);
    let data = map.integer(data_key).unwrap_or_default() & 15;
    map.remove(id_key);
    map.remove(data_key);
    map.insert(state_key, Value::Map(block_state_for_id((id << 4) | data)));
}

pub fn flatten_falling_block(map: &mut MapType) {
    let id = if map.get("Block").is_some() {
        legacy_block(map, "Block")
    } else {
        map.integer("TileID")
            .unwrap_or_else(|| map.integer("Tile").unwrap_or_default() & 255)
    };
    let data = map.integer("Data").unwrap_or_default() & 15;
    for key in ["Block", "Data", "TileID", "Tile"] {
        map.remove(key);
    }
    map.insert(
        "BlockState",
        Value::Map(block_state_for_id((id << 4) | data)),
    );
}

pub fn register_entity_flattening(registry: &mut MCTypeRegistry) -> Result<()> {
    let version = encode_version(V17W47A, 3);
    let kind = DataKind::Entity;
    registry.add_converter_for_id(kind, version, "minecraft:falling_block", |map, _| {
        flatten_falling_block(map);
        Ok(())
    })?;
    for (entity, old_id, data, state) in [
        (
            "minecraft:enderman",
            "carried",
            "carriedData",
            "carriedBlockState",
        ),
        ("minecraft:arrow", "inTile", "inData", "inBlockState"),
        (
            "minecraft:spectral_arrow",
            "inTile",
            "inData",
            "inBlockState",
        ),
    ] {
        registry.add_converter_for_id(kind, version, entity, move |map, _| {
            flatten_entity_fields(map, old_id, data, state);
            Ok(())
        })?;
    }
    for entity in [
        "egg",
        "ender_pearl",
        "fireball",
        "potion",
        "small_fireball",
        "snowball",
        "wither_skull",
        "xp_bottle",
    ] {
        registry.add_converter_for_id(kind, version, format!("minecraft:{entity}"), |map, _| {
            map.remove("inTile");
            Ok(())
        })?;
    }
    for entity in [
        "commandblock_minecart",
        "minecart",
        "chest_minecart",
        "furnace_minecart",
        "tnt_minecart",
        "hopper_minecart",
        "spawner_minecart",
    ] {
        registry.add_converter_for_id(kind, version, format!("minecraft:{entity}"), |map, _| {
            flatten_entity_fields(map, "DisplayTile", "DisplayData", "DisplayState");
            Ok(())
        })?;
    }
    Ok(())
}

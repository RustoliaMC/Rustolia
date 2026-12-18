//! The pre-flattening numeric registries and 1.13 item and entity migrations.

use std::{
    collections::HashMap,
    sync::{Arc, LazyLock},
};

use super::{MapTag as MapType, NbtValue as Value};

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
    // Canvas's table uses only quoted string values and one Properties compound.
    let text = text.strip_prefix("{Name:'")?.strip_suffix('}')?;
    let (name, rest) = text.split_once('\'')?;
    let props = rest
        .strip_prefix(",Properties:{")
        .and_then(|s| s.strip_suffix('}'));
    let properties: Vec<_> = props
        .into_iter()
        .flat_map(|s| s.split(','))
        .filter_map(|pair| {
            let (key, value) = pair.split_once(':')?;
            Some((key, value.strip_prefix('\'')?.strip_suffix('\'')?))
        })
        .collect();
    Some(block_state(name, &properties))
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
            Value::Compound(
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
            map.insert("tag", Value::Compound(MapType::new()));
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
    map.insert(
        state_key,
        Value::Compound(block_state_for_id((id << 4) | data)),
    );
}

pub fn flatten_falling_block(map: &mut MapType) {
    let id = if map.get("Block").is_some() {
        map.get("Block")
            .and_then(Value::java_int)
            .or_else(|| map.string("Block").map(|name| block_id(&name)))
            .unwrap_or_default()
    } else {
        map.get("TileID")
            .and_then(Value::java_int)
            .unwrap_or_else(|| map.int("Tile") & 255)
    };
    let data = map.integer("Data").unwrap_or_default() & 15;
    for key in ["Block", "Data", "TileID", "Tile"] {
        map.remove(key);
    }
    map.insert(
        "BlockState",
        Value::Compound(block_state_for_id((id << 4) | data)),
    );
}

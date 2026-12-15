//! Flatten legacy statistics and scoreboard criteria.

use std::{collections::HashMap, sync::LazyLock};

use super::{
    MapTag as MapType, NbtValue as Value, identifier_parts,
    legacy::{flatten_block_name, flatten_item_name, pairs, table},
};
static CUSTOM: LazyLock<HashMap<&str, &str>> =
    LazyLock::new(|| pairs(table!("custom_map")).collect());
static ITEM: LazyLock<HashMap<&str, &str>> = LazyLock::new(|| pairs(table!("item_keys")).collect());
static ENTITY: LazyLock<HashMap<&str, &str>> =
    LazyLock::new(|| pairs(table!("entity_keys")).collect());
static ENTITY_NAMES: LazyLock<HashMap<&str, &str>> =
    LazyLock::new(|| pairs(table!("entities")).collect());

pub fn legacy_key(key: &str) -> Option<(&'static str, String)> {
    if table!("skipped_stats").lines().any(|skip| skip == key) {
        return None;
    }
    if let Some(&name) = CUSTOM.get(key) {
        return Some(("minecraft:custom", name.into()));
    }
    let (prefix, rest) = key.split_once('.')?;
    let (category, id) = rest.split_once('.')?;
    let stat = &key[..prefix.len() + category.len() + 1];
    let id = id.replace('.', ":");
    if stat == "stat.mineBlock" {
        return Some(("minecraft:mined", flatten_block_name(&id)));
    }
    if let Some(&category) = ITEM.get(stat) {
        return Some((
            category,
            flatten_item_name(&id, 0).map_or(id, str::to_owned),
        ));
    }
    if let Some(&category) = ENTITY.get(stat) {
        return Some((
            category,
            ENTITY_NAMES
                .get(id.as_str())
                .copied()
                .map_or(id, str::to_owned),
        ));
    }
    None
}

pub fn flatten_stats(map: &mut MapType) {
    let mut stats = MapType::new();
    for (key, value) in std::mem::take(map).into_entries() {
        if let Some((category, key)) = value.as_f64().map(|_| key.as_str()).and_then(legacy_key) {
            if stats.get(category).is_none() {
                stats.insert(category, Value::Compound(MapType::new()));
            }
            if let Some(category) = stats.map_mut(category) {
                category.insert(key, value);
            }
        }
    }
    map.insert("stats", Value::Compound(stats));
}

fn flatten_criteria(map: &mut MapType, field: &str) {
    let Some(criteria) = map.string(field) else {
        return;
    };
    if table!("special_criteria")
        .lines()
        .any(|special| special == criteria)
    {
        return;
    }
    let pack = |name: &str| {
        identifier_parts(name).map_or_else(
            || name.to_owned(),
            |(namespace, path)| format!("{namespace}.{path}"),
        )
    };
    let name = legacy_key(&criteria).map_or_else(
        || "dummy".into(),
        |(category, id)| format!("{}:{}", pack(category), pack(&id)),
    );
    map.insert(field, name.into());
}

pub fn flatten_objective(map: &mut MapType) {
    flatten_criteria(map, "CriteriaName");
    if let Some(criteria) = map.map_mut("CriteriaType")
        && criteria.string("type").as_deref() == Some("_special")
    {
        flatten_criteria(criteria, "id");
    }
}

pub fn unpack_objective(map: &mut MapType) {
    let Some(name) = map.string("CriteriaName") else {
        return;
    };
    let parse = |part: &str| {
        let id = part.replacen('.', ":", 1);
        identifier_parts(&id).map(|(ns, path)| format!("{ns}:{path}"))
    };
    let (kind, id) = name
        .split_once(':')
        .and_then(|(kind, id)| Some((parse(kind)?, parse(id)?)))
        .unwrap_or_else(|| ("_special".into(), name));
    map.set(
        "CriteriaType",
        [("type", kind.into()), ("id", id.into())]
            .into_iter()
            .collect::<MapType>(),
    );
}

pub fn pack_objective(map: &mut MapType) {
    if let Some(criteria) = map.map("CriteriaType")
        && let (Some(kind), Some(id)) = (criteria.string("type"), criteria.string("id"))
    {
        let pack = |name: &str| {
            identifier_parts(name)
                .map_or_else(|| name.to_owned(), |(ns, path)| format!("{ns}.{path}"))
        };
        let name = if kind == "_special" {
            id
        } else {
            format!("{}:{}", pack(&kind), pack(&id))
        };
        map.remove("CriteriaType");
        map.set("CriteriaName", name);
    }
}

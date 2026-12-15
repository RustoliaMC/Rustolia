//! Reusable converters and legacy lookup tables.

pub mod chunk;
pub mod components;
pub mod legacy;
pub mod particle;
pub mod stats;

use std::sync::Arc;

use super::{
    DataKind, MCTypeRegistry, Result,
    hooks::{correct_namespace, enforce_for_path},
    types::{MapType, ObjectType, Value},
    versions::EncodedVersion,
};

pub type Renamer = Arc<dyn Fn(&str) -> Option<String> + Send + Sync>;

pub fn rename_string(map: &mut MapType, key: &str, rename: &dyn Fn(&str) -> Option<String>) {
    if let Some(new) = map.string(key).as_deref().and_then(rename) {
        map.insert(key, new.into());
    }
}

pub fn rename_keys(map: &mut MapType, rename: &dyn Fn(&str) -> Option<String>) {
    let empty = map.format().empty_map();
    let original = std::mem::replace(map, empty);
    let mut renamed = Vec::new();
    for (key, value) in original.into_entries() {
        let next = String::from_utf16(key.as_utf16())
            .ok()
            .as_deref()
            .and_then(rename);
        match next {
            Some(next) => renamed.push((next, value)),
            _ => {
                map.insert(key, value);
            }
        }
    }
    for (key, value) in renamed {
        map.insert(key, value);
    }
}

pub fn register_string_rename(
    registry: &mut MCTypeRegistry,
    version: EncodedVersion,
    kind: DataKind,
    rename: Renamer,
) -> Result<()> {
    registry.add_converter(kind, version, move |value, _| {
        if let Some(next) = value.as_string().as_deref().and_then(|id| rename(id)) {
            *value = next.into();
        }
        Ok(())
    })
}

pub fn register_item_rename(
    registry: &mut MCTypeRegistry,
    version: EncodedVersion,
    rename: Renamer,
) -> Result<()> {
    register_string_rename(registry, version, DataKind::ItemName, rename)
}

pub fn register_recipe_rename(
    registry: &mut MCTypeRegistry,
    version: EncodedVersion,
    rename: Renamer,
) -> Result<()> {
    register_string_rename(registry, version, DataKind::Recipe, rename)
}

pub fn register_block_rename(
    registry: &mut MCTypeRegistry,
    version: EncodedVersion,
    rename: Renamer,
) -> Result<()> {
    register_string_rename(registry, version, DataKind::BlockName, rename.clone())?;
    let state_name = rename.clone();
    registry.add_map_converter(DataKind::BlockState, version, move |map, _| {
        rename_string(map, "Name", &*state_name);
        Ok(())
    })?;
    registry.add_converter(DataKind::FlatBlockState, version, move |value, _| {
        if let Some(state) = value.as_string().filter(|name| !name.is_empty()) {
            let split = state
                .char_indices()
                .find(|&(offset, ch)| offset > 0 && matches!(ch, '[' | '{'))
                .map_or(state.len(), |(offset, _)| offset);
            let (name, rest) = state.split_at(split);
            if let Some(name) = rename(name) {
                *value = format!("{name}{rest}").into();
            }
        }
        Ok(())
    })
}

pub fn register_entity_rename(
    registry: &mut MCTypeRegistry,
    version: EncodedVersion,
    rename: Renamer,
) -> Result<()> {
    register_string_rename(registry, version, DataKind::EntityName, rename.clone())?;
    registry.add_map_converter(DataKind::Entity, version, move |map, _| {
        rename_string(map, "id", &*rename);
        Ok(())
    })
}

pub fn register_tile_entity_rename(
    registry: &mut MCTypeRegistry,
    version: EncodedVersion,
    rename: Renamer,
) -> Result<()> {
    registry.add_map_converter(DataKind::TileEntity, version, move |map, _| {
        rename_string(map, "id", &*rename);
        Ok(())
    })
}

pub fn register_advancements_rename(
    registry: &mut MCTypeRegistry,
    version: EncodedVersion,
    rename: Renamer,
) -> Result<()> {
    registry.add_map_converter(DataKind::Advancements, version, move |map, _| {
        rename_keys(map, &*rename);
        Ok(())
    })
}

pub fn register_options_rename(
    registry: &mut MCTypeRegistry,
    version: EncodedVersion,
    rename: Renamer,
) -> Result<()> {
    registry.add_map_converter(DataKind::Options, version, move |map, _| {
        rename_keys(map, &*rename);
        Ok(())
    })
}

pub fn rename_criteria(
    map: &mut MapType,
    advancement: &str,
    rename: &dyn Fn(&str) -> Option<String>,
) {
    if let Some(criteria) = map
        .map_mut(advancement)
        .and_then(|value| value.map_mut("criteria"))
    {
        rename_keys(criteria, rename);
    }
}

pub fn entity_to_variant(map: &mut MapType, key: &str, convert: impl Fn(i32) -> String) {
    if let Some(value) = map.get(key).and_then(Value::as_i32) {
        map.insert("variant", convert(value).into());
    }
}

pub fn rename_entity_variant(map: &mut MapType, rename: &dyn Fn(&str) -> Option<String>) {
    rename_string(map, "variant", rename);
}

pub fn add_flag_if_absent(map: &mut MapType, key: &str, default: bool) {
    if map.get(key).is_none() {
        map.insert(key, Value::Boolean(default));
    }
}

pub fn remove_feature_flags(map: &mut MapType, flags: &[&str]) {
    let Some(enabled) = map.typed_list_mut("enabled_features", ObjectType::String) else {
        return;
    };
    let mut removed = Vec::new();
    enabled.retain(|flag| {
        if flag
            .as_string()
            .is_some_and(|flag| flags.contains(&flag.as_str()))
        {
            removed.push(flag.clone());
            false
        } else {
            true
        }
    });
    if !removed.is_empty() {
        if let Some(existing) = map.list_or_create("removed_features", ObjectType::String) {
            existing.extend(removed);
        } else {
            map.insert("removed_features", Value::List(removed));
        }
    }
}

fn rename_list(map: &mut MapType, list: &str, key: &str, rename: &dyn Fn(&str) -> Option<String>) {
    if let Some(list) = map.typed_list_mut(list, ObjectType::Map) {
        for item in list.iter_mut().filter_map(Value::as_map_mut) {
            rename_string(item, key, rename);
        }
    }
}

pub fn rename_enchantments(map: &mut MapType, rename: &dyn Fn(&str) -> Option<String>) {
    if let Some(tag) = map.map_mut("tag") {
        let namespaced = |id: &str| rename(&correct_namespace(id));
        for key in ["Enchantments", "StoredEnchantments"] {
            rename_list(tag, key, "id", &namespaced);
        }
    }
}

#[derive(Clone, Copy)]
pub enum AttributeLayout {
    Legacy,
    ComponentWrapper,
    ComponentList,
}

pub fn register_attribute_rename(
    registry: &mut MCTypeRegistry,
    version: EncodedVersion,
    layout: AttributeLayout,
    rename: Renamer,
) -> Result<()> {
    let (attributes, name) = match layout {
        AttributeLayout::Legacy => ("Attributes", "Name"),
        _ => ("attributes", "id"),
    };
    for kind in [DataKind::Entity, DataKind::Player] {
        let rename = rename.clone();
        registry.add_map_converter(kind, version, move |map, _| {
            rename_list(map, attributes, name, &*rename);
            Ok(())
        })?;
    }
    let kind = match layout {
        AttributeLayout::Legacy => DataKind::ItemStack,
        _ => DataKind::DataComponents,
    };
    registry.add_map_converter(kind, version, move |map, _| {
        match layout {
            AttributeLayout::Legacy => {
                if let Some(tag) = map.map_mut("tag") {
                    rename_list(tag, "AttributeModifiers", "AttributeName", &*rename);
                }
            }
            AttributeLayout::ComponentWrapper => {
                if let Some(wrapper) = map.map_mut("minecraft:attribute_modifiers") {
                    rename_list(wrapper, "modifiers", "type", &*rename);
                }
            }
            AttributeLayout::ComponentList => {
                rename_list(map, "minecraft:attribute_modifiers", "type", &*rename)
            }
        }
        Ok(())
    })
}

pub fn update_attribute_base(map: &mut MapType, target: &str, update: impl Fn(f64) -> f64) {
    if let Some(attributes) = map.typed_list_mut("attributes", ObjectType::Map) {
        for entry in attributes.iter_mut().filter_map(Value::as_map_mut) {
            if correct_namespace(&entry.string("id").unwrap_or_default()) == target {
                entry.insert(
                    "base",
                    Value::double(update(entry.number("base").unwrap_or_default())),
                );
            }
        }
    }
}

fn poi_records(map: &mut MapType, mut update: impl FnMut(&mut Vec<Value>)) {
    if let Some(sections) = map.map_mut("Sections") {
        for records in sections
            .values_mut()
            .filter_map(Value::as_map_mut)
            .filter_map(|section| section.typed_list_mut("Records", ObjectType::Map))
        {
            update(records);
        }
    }
}

pub fn rename_poi(map: &mut MapType, rename: &dyn Fn(&str) -> Option<String>) {
    poi_records(map, |records| {
        for record in records.iter_mut().filter_map(Value::as_map_mut) {
            rename_string(record, "type", rename);
        }
    });
}

pub fn delete_poi(map: &mut MapType, delete: impl Fn(&str) -> bool) {
    poi_records(map, |records| {
        records.retain(|record| {
            !record
                .as_map()
                .and_then(|map| map.string("type"))
                .as_deref()
                .is_some_and(&delete)
        });
    });
}

pub fn register_poi_rename(
    registry: &mut MCTypeRegistry,
    version: EncodedVersion,
    rename: Renamer,
) -> Result<()> {
    registry.add_map_converter(DataKind::PoiChunk, version, move |map, _| {
        rename_poi(map, &*rename);
        Ok(())
    })
}

pub fn register_stats_rename(
    registry: &mut MCTypeRegistry,
    version: EncodedVersion,
    rename: Renamer,
) -> Result<()> {
    let criteria_rename = rename.clone();
    registry.add_map_converter(DataKind::Objective, version, move |map, _| {
        if let Some(criteria) = map.map_mut("CriteriaType")
            && criteria.string("type").as_deref() == Some("minecraft:custom")
        {
            rename_string(criteria, "id", &*criteria_rename);
        }
        Ok(())
    })?;
    registry.add_map_converter(DataKind::Stats, version, move |map, _| {
        if let Some(custom) = map
            .map_mut("stats")
            .and_then(|stats| stats.map_mut("minecraft:custom"))
        {
            rename_keys(custom, &*rename);
        }
        Ok(())
    })
}

pub fn rename_chunk_status(map: &mut MapType, rename: &dyn Fn(&str) -> Option<String>) {
    enforce_for_path(map, "Status");
    rename_string(map, "Status", rename);
    if let Some(retrogen) = map.map_mut("below_zero_retrogen") {
        enforce_for_path(retrogen, "target_status");
        rename_string(retrogen, "target_status", rename);
    }
}

pub fn register_tile_entity_removal(
    registry: &mut MCTypeRegistry,
    version: EncodedVersion,
    id: String,
    removed: impl Fn(&str, &str, [i32; 3], Option<&MapType>) + Send + Sync + 'static,
) -> Result<()> {
    let item_id = id.clone();
    registry.add_map_converter(DataKind::ItemStack, version, move |map, _| {
        if let Some(components) = map.map_mut("components") {
            remove_tile_entity(components, "minecraft:block_entity_data", &item_id);
        }
        Ok(())
    })?;
    let falling_id = id.clone();
    registry.add_converter_for_id(
        DataKind::Entity,
        version,
        "minecraft:falling_block",
        move |map, _| {
            remove_tile_entity(map, "TileEntityData", &falling_id);
            Ok(())
        },
    )?;
    let structure_id = id.clone();
    registry.add_map_converter(DataKind::Structure, version, move |map, _| {
        if let Some(blocks) = map.list_mut("blocks") {
            for block in blocks.iter_mut().filter_map(Value::as_map_mut) {
                remove_tile_entity(block, "nbt", &structure_id);
            }
        }
        Ok(())
    })?;
    registry.add_map_converter(DataKind::Chunk, version, move |map, ctx| {
        let world = map
            .map("__context")
            .and_then(|context| context.string("level_identifier"));
        if let Some(entities) = map.list_mut("block_entities") {
            entities.retain(|value| {
                let Some(entity) = value
                    .as_map()
                    .filter(|entity| entity.string("id").as_deref() == Some(&id))
                else {
                    return true;
                };
                if let (Some(world), Some(x), Some(y), Some(z)) = (
                    world.as_deref(),
                    entity.integer("x"),
                    entity.integer("y"),
                    entity.integer("z"),
                ) {
                    let persistent = (ctx.format == super::types::Types::Nbt)
                        .then(|| entity.map("PublicBukkitValues"))
                        .flatten();
                    removed(world, &id, [x, y, z], persistent);
                }
                false
            });
        }
        Ok(())
    })
}

fn remove_tile_entity(map: &mut MapType, key: &str, id: &str) {
    if map.map(key).and_then(|value| value.string("id")).as_deref() == Some(id) {
        map.remove(key);
    }
}

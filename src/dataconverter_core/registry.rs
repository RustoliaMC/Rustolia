//! Canvas schema type identities and datatype registration.

use super::{
    Conversion, Error, Result,
    types::{MapType, Value},
    versions::EncodedVersion,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataShape {
    /// Canvas `MCDataType`.
    Map,
    /// Canvas `IDDataType`.
    IdentifiedMap,
    /// Canvas `DynamicDataType`.
    Dynamic,
    /// Canvas `MCValueType`.
    Value,
}

impl DataShape {
    const fn is_map(self) -> bool {
        matches!(self, Self::Map | Self::IdentifiedMap)
    }
}

macro_rules! data_types {
    ($($kind:ident, $constant:ident, $name:literal, $shape:ident;)*) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
        pub enum DataKind { $($kind),* }

        impl DataKind {
            pub const ALL: &'static [Self] = &[$(Self::$kind),*];

            pub const fn name(self) -> &'static str {
                match self { $(Self::$kind => $name),* }
            }

            pub const fn field_name(self) -> &'static str {
                match self { $(Self::$kind => stringify!($constant)),* }
            }

            pub const fn shape(self) -> DataShape {
                match self { $(Self::$kind => DataShape::$shape),* }
            }
        }

        impl MCTypeRegistry {
            $(pub const $constant: DataKind = DataKind::$kind;)*
        }
    }
}

#[derive(Default)]
pub struct MCTypeRegistry {
    pub(crate) rules: std::collections::BTreeMap<DataKind, super::engine::Rules>,
}

data_types! {
    Level, LEVEL, "Level", Map;
    LightweightLevel, LIGHTWEIGHT_LEVEL, "LightweightLevel", Map;
    Player, PLAYER, "Player", Map;
    Chunk, CHUNK, "Chunk", Map;
    Hotbar, HOTBAR, "CreativeHotbar", Map;
    Options, OPTIONS, "Options", Map;
    Structure, STRUCTURE, "Structure", Map;
    Stats, STATS, "Stats", Map;
    Advancements, ADVANCEMENTS, "Advancements", Map;
    PoiChunk, POI_CHUNK, "PoiChunk", Map;
    EntityChunk, ENTITY_CHUNK, "EntityChunk", Map;
    TileEntity, TILE_ENTITY, "TileEntity", IdentifiedMap;
    ItemStack, ITEM_STACK, "ItemStack", IdentifiedMap;
    BlockState, BLOCK_STATE, "BlockState", Dynamic;
    FlatBlockState, FLAT_BLOCK_STATE, "FlatBlockState", Value;
    DataComponents, DATA_COMPONENTS, "DataComponents", Map;
    VillagerTrade, VILLAGER_TRADE, "VillagerTrade", Map;
    Particle, PARTICLE, "Particle", Dynamic;
    EntityName, ENTITY_NAME, "EntityName", Value;
    Entity, ENTITY, "Entity", IdentifiedMap;
    BlockName, BLOCK_NAME, "BlockName", Value;
    ItemName, ITEM_NAME, "ItemName", Value;
    UntaggedSpawner, UNTAGGED_SPAWNER, "Spawner", Map;
    StructureFeature, STRUCTURE_FEATURE, "StructureFeature", Map;
    Objective, OBJECTIVE, "Objective", Map;
    Team, TEAM, "Team", Map;
    Recipe, RECIPE, "RecipeName", Value;
    Biome, BIOME, "Biome", Value;
    WorldGenSettings, WORLD_GEN_SETTINGS, "WorldGenSettings", Map;
    GameEventName, GAME_EVENT_NAME, "GameEventName", Value;
    TextComponent, TEXT_COMPONENT, "TextComponent", Dynamic;
    EntityEquipment, ENTITY_EQUIPMENT, "EntityEquipment", Map;
    MultiNoiseBiomeSourceParameterList, MULTI_NOISE_BIOME_SOURCE_PARAMETER_LIST, "MultiNoiseBiomeSourceParameterList", Value;
    SavedDataRandomSequences, SAVED_DATA_RANDOM_SEQUENCES, "SavedData/RandomSequences", Map;
    SavedDataScoreboard, SAVED_DATA_SCOREBOARD, "SavedData/Scoreboard", Map;
    SavedDataStructureFeatureIndices, SAVED_DATA_STRUCTURE_FEATURE_INDICES, "SavedData/StructureFeatureIndices", Map;
    SavedDataMapData, SAVED_DATA_MAP_DATA, "SavedData/MapData", Map;
    SavedDataRaids, SAVED_DATA_RAIDS, "SavedData/Raids", Map;
    SavedDataCommandStorage, SAVED_DATA_COMMAND_STORAGE, "SavedData/CommandStorage", Map;
    SavedDataMapIndex, SAVED_DATA_MAP_INDEX, "SavedData/IdCounts", Map;
    SavedDataTickets, SAVED_DATA_TICKETS, "SavedData/Tickets", Map;
    SavedDataWorldBorder, SAVED_DATA_WORLD_BORDER, "SavedData/WorldBorder", Map;
    DataconverterCustomTypeCommand, DATACONVERTER_CUSTOM_TYPE_COMMAND, "DC_Custom/Command", Dynamic;
}

impl MCTypeRegistry {
    pub const BLOCK_ENTITY: DataKind = DataKind::TileEntity;
    pub const TYPE_COUNT: usize = DataKind::ALL.len();

    pub fn by_name(name: &str) -> Option<DataKind> {
        DataKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.name() == name)
    }

    /// Resolve an exact field name from Canvas's MCTypeRegistry.
    pub fn by_field_name(name: &str) -> Option<DataKind> {
        DataKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.field_name() == name)
    }

    /// Register a converter for a map or dynamic datatype. As in Canvas, a
    /// replacement becomes the input of every subsequent hook and converter.
    pub fn add_structure_converter(
        &mut self,
        kind: DataKind,
        version: EncodedVersion,
        convert: impl Fn(&mut Value, &Conversion<'_>) -> Result<Option<Value>> + Send + Sync + 'static,
    ) -> Result<()> {
        require_structure(kind)?;
        self.add_converter(kind, version, apply_replacement(kind, convert))
    }

    /// Register an MCValueType converter. Returning `None` keeps the current
    /// value, including any replacement produced earlier in the interval.
    pub fn add_value_converter(
        &mut self,
        kind: DataKind,
        version: EncodedVersion,
        convert: impl Fn(&mut Value, &Conversion<'_>) -> Result<Option<Value>> + Send + Sync + 'static,
    ) -> Result<()> {
        if kind.shape() != DataShape::Value {
            return Err(Error::UnsupportedType(kind.name()));
        }
        self.add_converter(kind, version, apply_replacement(kind, convert))
    }

    /// Register an IDDataType converter at its position in the structure
    /// converter sequence. The ID is compared exactly after the pre-hooks.
    pub fn add_replacing_converter_for_id(
        &mut self,
        kind: DataKind,
        version: EncodedVersion,
        id: impl Into<String>,
        convert: impl Fn(&mut MapType, &Conversion<'_>) -> Result<Option<MapType>>
        + Send
        + Sync
        + 'static,
    ) -> Result<()> {
        require_identified(kind)?;
        self.add_converter_for_id(kind, version, id, move |map, ctx| {
            if let Some(replacement) = convert(map, ctx)? {
                *map = replacement;
            }
            Ok(())
        })
    }

    /// Register a walker at an encoded minimum version (including its step).
    /// The engine selects the single nearest bucket at the target version.
    pub fn add_structure_walker(
        &mut self,
        kind: DataKind,
        minimum: EncodedVersion,
        walker: impl Fn(&mut Value, &Conversion<'_>) -> Result<Option<Value>> + Send + Sync + 'static,
    ) -> Result<()> {
        require_structure(kind)?;
        self.add_walker(kind, minimum, apply_replacement(kind, walker));
        Ok(())
    }

    /// Register an IDDataType walker. The engine selects the ID once, after
    /// the structure walkers have run, and keeps that bucket for the walk.
    pub fn add_replacing_walker_for_id(
        &mut self,
        kind: DataKind,
        minimum: EncodedVersion,
        id: impl Into<String>,
        walker: impl Fn(&mut Value, &Conversion<'_>) -> Result<Option<Value>> + Send + Sync + 'static,
    ) -> Result<()> {
        require_identified(kind)?;
        self.add_walker_for_id(kind, minimum, id, apply_replacement(kind, walker));
        Ok(())
    }

    /// Register a versioned structure hook for any Canvas datatype class.
    /// IDDataType inherits these hooks and runs them around the ID dispatch.
    pub fn add_structure_hook(
        &mut self,
        kind: DataKind,
        minimum: EncodedVersion,
        pre: impl Fn(&mut Value, &Conversion<'_>) -> Result<Option<Value>> + Send + Sync + 'static,
        post: impl Fn(&mut Value, &Conversion<'_>) -> Result<Option<Value>> + Send + Sync + 'static,
    ) {
        self.add_hook(
            kind,
            minimum,
            apply_replacement(kind, pre),
            apply_replacement(kind, post),
        );
    }
}

fn require_structure(kind: DataKind) -> Result<()> {
    if kind.shape() == DataShape::Value {
        return Err(Error::UnsupportedType(kind.name()));
    }
    Ok(())
}

fn require_identified(kind: DataKind) -> Result<()> {
    if kind.shape() != DataShape::IdentifiedMap {
        return Err(Error::UnsupportedType(kind.name()));
    }
    Ok(())
}

fn apply_replacement(
    kind: DataKind,
    rule: impl Fn(&mut Value, &Conversion<'_>) -> Result<Option<Value>> + Send + Sync,
) -> impl Fn(&mut Value, &Conversion<'_>) -> Result<()> + Send + Sync {
    move |value, ctx| {
        let replacement = rule(value, ctx)?;
        let current = replacement.as_ref().unwrap_or(value);
        if kind.shape().is_map() && current.as_map().is_none() {
            return Err(Error::UnsupportedValue("expected map datatype replacement"));
        }
        if let Some(replacement) = replacement {
            *value = replacement;
        }
        Ok(())
    }
}

impl MCTypeRegistry {
    /// Instantiate the core rules whose behavior is defined by the reusable
    /// converters. Version modules can install their own rules on an empty
    /// registry to reproduce the full schema and original insertion order.
    pub fn with_core_rules() -> Result<Self> {
        use super::{
            converters::{chunk, components, legacy, particle, stats},
            hooks::{enforce_namespaced_id, enforce_namespaced_value, unchanged},
            versions::{V17W47A, encode_version},
            walkers::WalkerUtils,
        };

        let mut registry = Self::new();
        for (kind, major) in [
            (DataKind::ItemStack, 99),
            (DataKind::TileEntity, 704),
            (DataKind::Entity, 705),
        ] {
            registry.add_hook(
                kind,
                encode_version(major, 0),
                enforce_namespaced_id("id"),
                unchanged,
            );
        }
        for (kind, major) in [
            (DataKind::BlockName, 99),
            (DataKind::ItemName, 99),
            (DataKind::EntityName, 705),
            (DataKind::Biome, 1125),
        ] {
            registry.add_hook(
                kind,
                encode_version(major, 0),
                enforce_namespaced_value,
                unchanged,
            );
        }

        registry.add_map_converter(DataKind::Chunk, encode_version(V17W47A, 1), |map, _| {
            chunk::flatten_chunk(map)
        })?;
        legacy::register_entity_flattening(&mut registry)?;
        registry.add_map_converter(DataKind::ItemStack, encode_version(V17W47A, 4), |map, _| {
            legacy::flatten_item_stack(map);
            Ok(())
        })?;
        for (major, step, id) in [
            (V17W47A, 5, "minecraft:spawn_egg"),
            (3209, 0, "minecraft:pig_spawn_egg"),
        ] {
            registry.add_converter_for_id(
                DataKind::ItemStack,
                encode_version(major, step),
                id,
                |map, _| {
                    legacy::flatten_spawn_egg(map);
                    Ok(())
                },
            )?;
        }
        registry.add_map_converter(DataKind::Stats, encode_version(V17W47A, 6), |map, _| {
            stats::flatten_stats(map);
            Ok(())
        })?;
        registry.add_map_converter(DataKind::Objective, encode_version(V17W47A, 6), |map, _| {
            stats::flatten_objective(map);
            Ok(())
        })?;

        let particle_version = encode_version(3818, 4);
        registry.add_structure_converter(DataKind::Particle, particle_version, |value, _| {
            Ok(value
                .as_string()
                .map(|flat| Value::Map(particle::convert_particle(&flat))))
        })?;
        registry.add_structure_walker(DataKind::Particle, particle_version, |value, ctx| {
            if let Some(map) = value.as_map_mut() {
                WalkerUtils::field(DataKind::ItemStack, map, "item", ctx)?;
                WalkerUtils::field(DataKind::BlockState, map, "block_state", ctx)?;
            }
            Ok(None)
        })?;

        let components_version = encode_version(3818, 5);
        registry.add_map_converter(DataKind::ItemStack, components_version, |map, _| {
            *map = components::convert_item(map);
            Ok(())
        })?;
        registry.add_walker(DataKind::ItemStack, components_version, |value, ctx| {
            if let Some(map) = value.as_map_mut() {
                WalkerUtils::field(DataKind::ItemName, map, "id", ctx)?;
                WalkerUtils::field(DataKind::DataComponents, map, "components", ctx)?;
            }
            Ok(())
        });
        for major in [3088, 3441, 4185, 4295, 4882, 4997] {
            registry.add_map_converter(DataKind::Chunk, encode_version(major, 0), |map, _| {
                chunk::add_blending_data(map);
                Ok(())
            })?;
        }
        Ok(registry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dataconverter_core::{
        MCDataConverter,
        hooks::enforce_namespaced_id,
        types::{self, Types},
        versions::encode_version,
        walkers::WalkerUtils,
    };
    use serde_json::{Value as Json, json};

    fn run(
        converter: &MCDataConverter,
        kind: DataKind,
        input: Json,
        from: EncodedVersion,
        to: EncodedVersion,
    ) -> Json {
        let mut value = types::from_json(&input).unwrap();
        converter
            .convert_with_subversion(kind, &mut value, Types::Json, from, to)
            .unwrap();
        types::to_json(&value).unwrap()
    }

    fn record(
        label: &'static str,
    ) -> impl Fn(&mut Value, &Conversion<'_>) -> Result<Option<Value>> + Send + Sync {
        move |value, _| {
            value
                .as_map_mut()
                .unwrap()
                .list_mut("trace")
                .unwrap()
                .push(label.into());
            Ok(None)
        }
    }

    fn append(
        suffix: &'static str,
    ) -> impl Fn(&mut Value, &Conversion<'_>) -> Result<Option<Value>> + Send + Sync {
        move |value, _| {
            let mut updated = value.as_string().unwrap();
            updated.push_str(suffix);
            Ok(Some(updated.into()))
        }
    }

    #[test]
    fn mc_data_type_uses_stable_converter_order_and_target_walker_floor() {
        let mut registry = MCTypeRegistry::new();
        let kind = MCTypeRegistry::LEVEL;
        let from = encode_version(1451, 1);
        let step = encode_version(1451, 2);
        let to = encode_version(1451, 3);
        registry.add_structure_hook(
            kind,
            step,
            record("source pre"),
            record("unused source post"),
        );
        registry.add_structure_hook(kind, to, record("target pre 1"), record("target post 1"));
        registry.add_structure_hook(kind, to, record("target pre 2"), record("target post 2"));
        for (version, label) in [
            (to, "last"),
            (step, "first at step"),
            (from, "excluded"),
            (step, "second at step"),
            (encode_version(1451, 4), "future"),
        ] {
            registry
                .add_structure_converter(kind, version, move |value, ctx| {
                    assert_eq!((ctx.from, ctx.to), (from, to));
                    let mut replacement = value.clone();
                    let _ = record(label)(&mut replacement, ctx)?;
                    Ok(Some(replacement))
                })
                .unwrap();
        }
        assert_eq!(
            registry.add_structure_converter(kind, encode_version(1451, 8), record("invalid")),
            Err(Error::UnregisteredVersion(encode_version(1451, 8)))
        );
        for (minimum, label) in [
            (step, "old walker"),
            (to, "walker 1"),
            (to, "walker 2"),
            (encode_version(1451, 8), "future walker"),
        ] {
            registry
                .add_structure_walker(kind, minimum, record(label))
                .unwrap();
        }
        assert_eq!(
            run(
                &MCDataConverter::new(registry),
                kind,
                json!({"trace":[]}),
                from,
                to
            ),
            json!({"trace":[
                "source pre", "first at step", "target post 2", "target post 1",
                "source pre", "second at step", "target post 2", "target post 1",
                "target pre 1", "target pre 2", "last", "target post 2", "target post 1",
                "target pre 1", "target pre 2", "walker 1", "walker 2",
                "target post 2", "target post 1"
            ]})
        );
    }

    #[test]
    fn id_data_type_matches_exact_ids_and_locks_walker_dispatch_after_structure_walk() {
        let mut registry = MCTypeRegistry::new();
        let kind = MCTypeRegistry::ENTITY;
        let from = encode_version(1451, 1);
        let step = encode_version(1451, 2);
        let to = encode_version(1451, 3);
        registry.add_structure_hook(
            kind,
            step,
            |value, ctx| {
                enforce_namespaced_id("id")(value, ctx)?;
                record("pre")(value, ctx)
            },
            record("post"),
        );
        registry
            .add_replacing_converter_for_id(kind, step, "old", |_, _| {
                panic!("registration IDs must be matched exactly")
            })
            .unwrap();
        registry
            .add_structure_converter(kind, step, |value, ctx| {
                assert_eq!(
                    value.as_map().unwrap().string("id").as_deref(),
                    Some("minecraft:old")
                );
                record("structure converter")(value, ctx)
            })
            .unwrap();
        registry
            .add_replacing_converter_for_id(kind, step, "minecraft:old", |map, _| {
                let mut replacement = map.clone();
                replacement.insert("id", "custom:converted".into());
                Ok(Some(replacement))
            })
            .unwrap();
        registry
            .add_replacing_converter_for_id(kind, step, "custom:converted", |map, _| {
                map.insert("converted", Value::Boolean(true));
                Ok(None)
            })
            .unwrap();
        registry
            .add_structure_walker(kind, to, |value, ctx| {
                let _ = record("structure walker")(value, ctx)?;
                value
                    .as_map_mut()
                    .unwrap()
                    .insert("id", "custom:alias".into());
                Ok(None)
            })
            .unwrap();
        registry
            .add_replacing_walker_for_id(kind, from, "custom:source", record("old bucket"))
            .unwrap();
        registry
            .add_replacing_walker_for_id(kind, step, "custom:source", |value, ctx| {
                let mut replacement = value.clone();
                replacement
                    .as_map_mut()
                    .unwrap()
                    .insert("id", "custom:changed".into());
                let _ = record("ID walker 1")(&mut replacement, ctx)?;
                Ok(Some(replacement))
            })
            .unwrap();
        registry
            .add_replacing_walker_for_id(kind, step, "custom:source", record("ID walker 2"))
            .unwrap();
        registry
            .add_replacing_walker_for_id(kind, to, "custom:changed", record("redispatched"))
            .unwrap();
        registry.copy_walkers_for_id(kind, to, "custom:source", "custom:alias");
        assert!(registry.has_walkers_for_id(kind, "custom:alias"));
        assert!(!registry.has_walkers_for_id(kind, "alias"));
        assert_eq!(
            run(
                &MCDataConverter::new(registry),
                kind,
                json!({"id":"old","trace":[]}),
                from,
                to
            ),
            json!({"id":"custom:changed","converted":true,"trace":[
                "pre", "post", "pre", "structure converter", "post", "pre", "post", "pre", "post",
                "pre", "structure walker", "ID walker 1", "ID walker 2", "post"
            ]})
        );
    }

    #[test]
    fn dynamic_data_type_replaces_scalars_and_walks_keys_inside_target_hooks() {
        let mut registry = MCTypeRegistry::new();
        let kind = MCTypeRegistry::BLOCK_STATE;
        let from = encode_version(1451, 1);
        let step = encode_version(1451, 2);
        let to = encode_version(1451, 3);
        registry
            .add_value_converter(MCTypeRegistry::BLOCK_NAME, step, append("_new"))
            .unwrap();
        registry.add_structure_hook(kind, step, append("_pre"), append("_wrong_post"));
        registry
            .add_structure_converter(kind, step, |value, ctx| {
                let mut map = MapType::with_format(ctx.format);
                map.insert(value.as_string().unwrap(), Value::Int(42));
                Ok(Some(Value::Map(map)))
            })
            .unwrap();
        registry.add_structure_hook(
            kind,
            to,
            |value, _| {
                value
                    .as_map_mut()
                    .unwrap()
                    .insert("from_hook", Value::Int(7));
                Ok(None)
            },
            |value, _| {
                let map = value.as_map_mut().unwrap();
                let count = map
                    .remove("posts")
                    .and_then(|value| value.as_i32())
                    .unwrap_or(0);
                map.insert("posts", Value::Int(count + 1));
                Ok(None)
            },
        );
        registry
            .add_structure_walker(kind, to, |value, ctx| {
                WalkerUtils::keys(MCTypeRegistry::BLOCK_NAME, value.as_map_mut().unwrap(), ctx)?;
                Ok(None)
            })
            .unwrap();
        assert_eq!(
            run(
                &MCDataConverter::new(registry),
                kind,
                json!("block"),
                from,
                to
            ),
            json!({"block_pre_new":42,"from_hook_new":7,"posts_new":1,"posts":1})
        );
    }

    #[test]
    fn mc_value_type_preserves_none_and_runs_post_hooks_in_registration_order() {
        let mut registry = MCTypeRegistry::new();
        let kind = MCTypeRegistry::ITEM_NAME;
        let from = encode_version(1451, 1);
        let step = encode_version(1451, 2);
        let to = encode_version(1451, 3);
        registry
            .add_value_converter(kind, from, |_, _| Ok(None))
            .unwrap();
        registry
            .add_value_converter(kind, step, append("_converted"))
            .unwrap();
        registry
            .add_value_converter(kind, step, |_, _| Ok(None))
            .unwrap();
        registry.add_structure_hook(kind, step, append("_pre"), append("_wrong_post"));
        registry.add_structure_hook(kind, to, append("_unused_pre1"), append("_post1"));
        registry.add_structure_hook(kind, to, append("_unused_pre2"), append("_post2"));
        assert_eq!(
            registry.add_structure_walker(kind, to, append("_walker")),
            Err(Error::UnsupportedType("ItemName"))
        );
        let converter = MCDataConverter::new(registry);
        assert_eq!(run(&converter, kind, json!(27), from - 1, from), json!(27));
        assert_eq!(
            run(&converter, kind, json!("item"), from, to),
            json!("item_pre_converted_post1_post2_pre_post1_post2")
        );
        assert_eq!(
            run(&converter, kind, json!("item"), step, to),
            json!("item")
        );
    }

    #[test]
    fn mc_type_registry_matches_all_canvas_fields_names_and_classes() {
        macro_rules! expected {
            ($($field:ident, $name:literal, $shape:ident;)*) => {
                [$((MCTypeRegistry::$field, stringify!($field), $name, DataShape::$shape)),*]
            };
        }

        let expected = expected! {
            LEVEL, "Level", Map;
            LIGHTWEIGHT_LEVEL, "LightweightLevel", Map;
            PLAYER, "Player", Map;
            CHUNK, "Chunk", Map;
            HOTBAR, "CreativeHotbar", Map;
            OPTIONS, "Options", Map;
            STRUCTURE, "Structure", Map;
            STATS, "Stats", Map;
            ADVANCEMENTS, "Advancements", Map;
            POI_CHUNK, "PoiChunk", Map;
            ENTITY_CHUNK, "EntityChunk", Map;
            TILE_ENTITY, "TileEntity", IdentifiedMap;
            ITEM_STACK, "ItemStack", IdentifiedMap;
            BLOCK_STATE, "BlockState", Dynamic;
            FLAT_BLOCK_STATE, "FlatBlockState", Value;
            DATA_COMPONENTS, "DataComponents", Map;
            VILLAGER_TRADE, "VillagerTrade", Map;
            PARTICLE, "Particle", Dynamic;
            ENTITY_NAME, "EntityName", Value;
            ENTITY, "Entity", IdentifiedMap;
            BLOCK_NAME, "BlockName", Value;
            ITEM_NAME, "ItemName", Value;
            UNTAGGED_SPAWNER, "Spawner", Map;
            STRUCTURE_FEATURE, "StructureFeature", Map;
            OBJECTIVE, "Objective", Map;
            TEAM, "Team", Map;
            RECIPE, "RecipeName", Value;
            BIOME, "Biome", Value;
            WORLD_GEN_SETTINGS, "WorldGenSettings", Map;
            GAME_EVENT_NAME, "GameEventName", Value;
            TEXT_COMPONENT, "TextComponent", Dynamic;
            ENTITY_EQUIPMENT, "EntityEquipment", Map;
            MULTI_NOISE_BIOME_SOURCE_PARAMETER_LIST, "MultiNoiseBiomeSourceParameterList", Value;
            SAVED_DATA_RANDOM_SEQUENCES, "SavedData/RandomSequences", Map;
            SAVED_DATA_SCOREBOARD, "SavedData/Scoreboard", Map;
            SAVED_DATA_STRUCTURE_FEATURE_INDICES, "SavedData/StructureFeatureIndices", Map;
            SAVED_DATA_MAP_DATA, "SavedData/MapData", Map;
            SAVED_DATA_RAIDS, "SavedData/Raids", Map;
            SAVED_DATA_COMMAND_STORAGE, "SavedData/CommandStorage", Map;
            SAVED_DATA_MAP_INDEX, "SavedData/IdCounts", Map;
            SAVED_DATA_TICKETS, "SavedData/Tickets", Map;
            SAVED_DATA_WORLD_BORDER, "SavedData/WorldBorder", Map;
            DATACONVERTER_CUSTOM_TYPE_COMMAND, "DC_Custom/Command", Dynamic;
        };
        assert_eq!(MCTypeRegistry::TYPE_COUNT, 43);
        assert_eq!(expected.len(), MCTypeRegistry::TYPE_COUNT);
        for (&kind, (constant, field, name, shape)) in DataKind::ALL.iter().zip(expected) {
            assert_eq!(kind, constant);
            assert_eq!(
                (kind.field_name(), kind.name(), kind.shape()),
                (field, name, shape)
            );
            assert_eq!(MCTypeRegistry::by_field_name(field), Some(kind));
            assert_eq!(MCTypeRegistry::by_name(name), Some(kind));
        }
        assert_eq!(MCTypeRegistry::BLOCK_ENTITY, MCTypeRegistry::TILE_ENTITY);
        assert_eq!(MCTypeRegistry::by_field_name("BLOCK_ENTITY"), None);
        assert_eq!(MCTypeRegistry::by_field_name("level"), None);
        assert_eq!(MCTypeRegistry::by_name("tileentity"), None);
        assert_eq!(MCTypeRegistry::by_name("HOTBAR"), None);
    }
}

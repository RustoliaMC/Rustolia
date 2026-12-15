//! Canvas schema type identities.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DataShape {
    Map,
    IdentifiedMap,
    Dynamic,
    Value,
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

    pub fn by_name(name: &str) -> Option<DataKind> {
        DataKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.name() == name)
    }
}

impl MCTypeRegistry {
    /// Instantiate the core rules whose behavior is defined by the reusable
    /// converters. Version modules can install their own rules on an empty
    /// registry to reproduce the full schema and original insertion order.
    pub fn with_core_rules() -> super::Result<Self> {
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
        registry.add_converter(DataKind::Particle, particle_version, |value, _| {
            if let Some(flat) = value.as_string() {
                *value = super::types::Value::Map(particle::convert_particle(&flat));
            }
            Ok(())
        })?;
        registry.add_walker(DataKind::Particle, particle_version, |value, ctx| {
            if let Some(map) = value.as_map_mut() {
                WalkerUtils::field(DataKind::ItemStack, map, "item", ctx)?;
                WalkerUtils::field(DataKind::BlockState, map, "block_state", ctx)?;
            }
            Ok(())
        });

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

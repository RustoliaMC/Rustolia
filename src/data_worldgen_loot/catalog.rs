//! Codec representations of the definitions produced by the built-in providers.

use super::{Error, ResourceKey, Result};
use serde_json::Value;

/// Data registries implemented by this subsystem.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registry {
    DimensionType,
    Carver,
    Feature,
    PlacedFeature,
    Structure,
    StructureSet,
    ProcessorList,
    TemplatePool,
    Biome,
    Noise,
    MaterialRule,
    MaterialCondition,
    BlockStateProvider,
    ConfiguredFeature,
    Dimension,
    NoiseSettings,
    DensityFunction,
    LootTable,
    Advancement,
}

impl Registry {
    pub const WORLDGEN: [Self; 17] = [
        Self::DimensionType,
        Self::Carver,
        Self::Feature,
        Self::PlacedFeature,
        Self::Structure,
        Self::StructureSet,
        Self::ProcessorList,
        Self::TemplatePool,
        Self::Biome,
        Self::Noise,
        Self::MaterialRule,
        Self::MaterialCondition,
        Self::BlockStateProvider,
        Self::DensityFunction,
        Self::NoiseSettings,
        Self::Dimension,
        Self::ConfiguredFeature,
    ];

    pub const fn path(self) -> &'static str {
        match self {
            Self::DimensionType => "dimension_type",
            Self::Carver => "worldgen/carver",
            Self::Feature => "worldgen/feature",
            Self::PlacedFeature => "worldgen/placed_feature",
            Self::Structure => "worldgen/structure",
            Self::StructureSet => "worldgen/structure_set",
            Self::ProcessorList => "worldgen/processor_list",
            Self::TemplatePool => "worldgen/template_pool",
            Self::Biome => "worldgen/biome",
            Self::Noise => "worldgen/noise",
            Self::MaterialRule => "worldgen/material_rule",
            Self::MaterialCondition => "worldgen/material_condition",
            Self::BlockStateProvider => "worldgen/block_state_provider",
            Self::ConfiguredFeature => "worldgen/configured_feature",
            Self::Dimension => "dimension",
            Self::NoiseSettings => "worldgen/noise_settings",
            Self::DensityFunction => "worldgen/density_function",
            Self::LootTable => "loot_table",
            Self::Advancement => "advancement",
        }
    }

    pub fn key(self, id: &str) -> Result<ResourceKey> {
        ResourceKey::parse(self.path(), id)
    }
}

/// Vanilla and the opt-in trade rebalance overlay.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pack {
    Vanilla,
    TradeRebalance,
}

/// Java source paths relative to `net/minecraft/data` for the 68 previously unmapped
/// inventory rows, including package annotations.
pub const UNMAPPED_SOURCES: &str = include_str!("data/unmapped_sources.txt");

#[derive(Clone, Debug, PartialEq)]
pub struct Definition {
    pub key: ResourceKey,
    /// Java classes relative to `net.minecraft.data` that register or compose this entry.
    pub sources: Vec<String>,
    pub value: Value,
}

/// Reads the registry's entries in a deterministic order. Loot tables are ordered by ID.
pub fn definitions(pack: Pack, registry: Registry) -> impl Iterator<Item = Result<Definition>> {
    let data = if pack == Pack::TradeRebalance {
        match registry {
            Registry::LootTable => include_str!("data/trade_rebalance_loot.jsonl"),
            _ => "",
        }
    } else {
        match registry {
            Registry::ConfiguredFeature => "",
            Registry::Dimension => "",
            Registry::NoiseSettings => "",
            Registry::DensityFunction => "",
            Registry::DimensionType => include_str!("data/dimension_type.jsonl"),
            Registry::Carver => include_str!("data/carver.jsonl"),
            Registry::Feature => include_str!("data/feature.jsonl"),
            Registry::PlacedFeature => include_str!("data/placed_feature.jsonl"),
            Registry::Structure => include_str!("data/structure.jsonl"),
            Registry::StructureSet => include_str!("data/structure_set.jsonl"),
            Registry::ProcessorList => include_str!("data/processor_list.jsonl"),
            Registry::TemplatePool => include_str!("data/template_pool.jsonl"),
            Registry::Biome => include_str!("data/biome.jsonl"),
            Registry::Noise => include_str!("data/noise.jsonl"),
            Registry::MaterialRule => include_str!("data/material_rule.jsonl"),
            Registry::MaterialCondition => include_str!("data/material_condition.jsonl"),
            Registry::BlockStateProvider => include_str!("data/block_state_provider.jsonl"),
            Registry::LootTable => include_str!("data/loot_table.jsonl"),
            Registry::Advancement => include_str!("data/advancement.jsonl"),
        }
    };
    data.lines().enumerate().map(move |(index, line)| {
        let (id, sources, value): (String, Vec<String>, Value) = serde_json::from_str(line)
            .map_err(|error| {
                Error::data(format!("{} row {}", registry.path(), index + 1), error)
            })?;
        Ok(Definition {
            key: registry.key(&id)?,
            sources,
            value,
        })
    })
}

/// Reads the entries contributed by one Java bootstrap or subprovider.
pub fn source_definitions(
    pack: Pack,
    registry: Registry,
    source: &str,
) -> impl Iterator<Item = Result<Definition>> {
    let source = source
        .strip_suffix(".java")
        .unwrap_or(source)
        .replace('/', ".");
    definitions(pack, registry).filter(move |entry| {
        entry
            .as_ref()
            .map_or(true, |entry| entry.sources.contains(&source))
    })
}

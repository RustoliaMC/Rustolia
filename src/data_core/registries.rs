//! World and reloadable datapack registry layers.

use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io,
};

use super::{
    CachedOutput, DataProvider, Identifier, PackOutput, invalid, output::save_json,
    recipes::VanillaRecipeProvider, vanilla,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegistryLayer {
    World,
    Reloadable,
}

impl RegistryLayer {
    pub const fn name(self) -> &'static str {
        match self {
            Self::World => "Registries for world",
            Self::Reloadable => "Registries for reloadable",
        }
    }

    pub const fn registry_paths(self) -> &'static [&'static str] {
        match self {
            Self::World => &[
                "dimension_type",
                "worldgen/biome",
                "chat_type",
                "worldgen/carver",
                "worldgen/feature",
                "worldgen/placed_feature",
                "worldgen/structure",
                "worldgen/structure_set",
                "worldgen/processor_list",
                "worldgen/template_pool",
                "worldgen/noise_settings",
                "worldgen/noise",
                "worldgen/density_function",
                "worldgen/material_rule",
                "worldgen/material_condition",
                "worldgen/world_preset",
                "worldgen/flat_level_generator_preset",
                "trim_pattern",
                "trim_material",
                "trial_spawner",
                "wolf_variant",
                "wolf_sound_variant",
                "pig_variant",
                "pig_sound_variant",
                "frog_variant",
                "cat_variant",
                "cat_sound_variant",
                "cow_variant",
                "cow_sound_variant",
                "sulfur_cube_archetype",
                "chicken_variant",
                "chicken_sound_variant",
                "zombie_nautilus_variant",
                "painting_variant",
                "damage_type",
                "worldgen/multi_noise_biome_source_parameter_list",
                "banner_pattern",
                "enchantment",
                "enchantment_provider",
                "jukebox_song",
                "instrument",
                "test_environment",
                "test_instance",
                "dialog",
                "world_clock",
                "timeline",
                "villager_trade",
                "trade_set",
                "decorated_pot_pattern",
                "block_transformer",
                "worldgen/block_state_provider",
            ],
            Self::Reloadable => &[
                "loot_table",
                "predicate",
                "context_float_provider",
                "context_int_provider",
                "item_modifier",
                "slot_source",
                "advancement",
                "recipe",
            ],
        }
    }
}

/// Codec-encoded values indexed by registry and resource key.
#[derive(Clone, Debug, Default)]
pub struct RegistryContents {
    pub entries: BTreeMap<Identifier, BTreeMap<Identifier, Value>>,
}

impl RegistryContents {
    pub fn insert(
        &mut self,
        registry: Identifier,
        element: Identifier,
        value: Value,
    ) -> Option<Value> {
        self.entries
            .entry(registry)
            .or_default()
            .insert(element, value)
    }

    pub fn get(&self, registry: &Identifier, element: &Identifier) -> Option<&Value> {
        self.entries.get(registry)?.get(element)
    }

    fn from_canvas(pack: &str, layer: RegistryLayer) -> io::Result<Self> {
        let mut result = Self::default();
        let key = format!("{pack}/{}", layer.name());
        let registries = layer.registry_paths();
        for (file, value) in &vanilla::REGISTRIES[&key] {
            let (namespace, path) = file
                .strip_prefix("data/")
                .and_then(|file| file.split_once('/'))
                .ok_or_else(|| invalid("invalid bundled registry path"))?;
            let registry = registries
                .iter()
                .copied()
                .filter(|registry| {
                    path.strip_prefix(registry)
                        .is_some_and(|rest| rest.starts_with('/'))
                })
                .max_by_key(|registry| registry.len())
                .ok_or_else(|| invalid(format!("unexpected registry path {path}")))?;
            let element = path[registry.len() + 1..]
                .strip_suffix(".json")
                .ok_or_else(|| invalid("expected registry JSON file"))?;
            result.insert(
                Identifier::parse(registry)?,
                Identifier::parse(&format!("{namespace}:{element}"))?,
                serde_json::from_str(value)?,
            );
        }
        Ok(result)
    }
}

pub struct RegistriesDatapackGenerator {
    layer: RegistryLayer,
    source: RegistrySource,
}

enum RegistrySource {
    Vanilla,
    TradeRebalance,
    Values(RegistryContents),
}

impl RegistriesDatapackGenerator {
    pub fn new(layer: RegistryLayer, contents: RegistryContents) -> Self {
        Self {
            layer,
            source: RegistrySource::Values(contents),
        }
    }
    pub fn vanilla(layer: RegistryLayer) -> Self {
        Self {
            layer,
            source: RegistrySource::Vanilla,
        }
    }
    pub fn trade_rebalance(layer: RegistryLayer) -> Self {
        Self {
            layer,
            source: RegistrySource::TradeRebalance,
        }
    }
}

impl DataProvider for RegistriesDatapackGenerator {
    fn name(&self) -> &str {
        self.layer.name()
    }

    fn run(&self, output: &PackOutput, cache: &mut dyn CachedOutput) -> io::Result<()> {
        match &self.source {
            RegistrySource::Values(contents) => {
                for (registry, elements) in &contents.entries {
                    if self.layer.registry_paths().contains(&registry.path()) {
                        let paths = output.registry_elements(registry)?;
                        for (key, value) in elements {
                            save_json(cache, &paths.json(key), value)?;
                        }
                    }
                }
                Ok(())
            }
            source => {
                let pack = match source {
                    RegistrySource::TradeRebalance => "trade_rebalance",
                    _ => "vanilla",
                };
                let vanilla_recipes = pack == "vanilla" && self.layer == RegistryLayer::Reloadable;
                vanilla::write_files(
                    &vanilla::REGISTRIES[&format!("{pack}/{}", self.name())],
                    output,
                    cache,
                    |path| {
                        !vanilla_recipes
                            || !(path.starts_with("data/minecraft/recipe/")
                                || path.starts_with("data/minecraft/advancement/recipes/"))
                    },
                )?;
                if vanilla_recipes {
                    VanillaRecipeProvider.run(output, cache)?;
                }
                Ok(())
            }
        }
    }
}

pub struct VanillaRegistries;

impl VanillaRegistries {
    pub fn world() -> io::Result<RegistryContents> {
        RegistryContents::from_canvas("vanilla", RegistryLayer::World)
    }
    pub fn reloadable() -> io::Result<RegistryContents> {
        RegistryContents::from_canvas("vanilla", RegistryLayer::Reloadable)
    }

    pub fn validate_biome_filters(contents: &RegistryContents) -> io::Result<()> {
        let biome = Identifier::parse("worldgen/biome")?;
        let placed_feature = Identifier::parse("worldgen/placed_feature")?;
        let Some(biomes) = contents.entries.get(&biome) else {
            return Ok(());
        };
        for (biome_id, biome) in biomes {
            let Some(steps) = biome.get("features").and_then(Value::as_array) else {
                continue;
            };
            for feature in steps.iter().filter_map(Value::as_array).flatten() {
                let feature = if let Some(id) = feature.as_str() {
                    contents
                        .get(&placed_feature, &Identifier::parse(id)?)
                        .ok_or_else(|| {
                            invalid(format!(
                                "biome {biome_id} references missing placed feature {id}"
                            ))
                        })?
                } else {
                    feature
                };
                let filtered = feature
                    .get("placement")
                    .and_then(Value::as_array)
                    .is_some_and(|modifiers| {
                        modifiers.iter().any(|modifier| {
                            matches!(modifier["type"].as_str(), Some("minecraft:biome" | "biome"))
                        })
                    });
                if !filtered {
                    return Err(invalid(format!(
                        "placed feature in biome {biome_id} lacks a biome filter"
                    )));
                }
            }
        }
        Ok(())
    }
}

pub struct PatchedRegistries {
    pub patches: RegistryContents,
    pub full: RegistryContents,
}

pub struct RegistryPatchGenerator;

impl RegistryPatchGenerator {
    pub fn apply(
        base: &RegistryContents,
        patches: RegistryContents,
        validators: impl FnOnce(&RegistryContents) -> io::Result<()>,
    ) -> io::Result<PatchedRegistries> {
        let mut full = base.clone();
        for (registry, entries) in &patches.entries {
            full.entries
                .entry(registry.clone())
                .or_default()
                .extend(entries.clone());
        }
        validators(&full)?;
        Ok(PatchedRegistries { patches, full })
    }

    pub fn world(
        base: &RegistryContents,
        patches: RegistryContents,
    ) -> io::Result<PatchedRegistries> {
        let changed: BTreeSet<_> = patches
            .entries
            .iter()
            .filter(|(_, entries)| !entries.is_empty())
            .map(|(id, _)| id.path())
            .collect();
        let validate =
            changed.contains("worldgen/biome") || changed.contains("worldgen/placed_feature");
        Self::apply(base, patches, |full| {
            if validate {
                VanillaRegistries::validate_biome_filters(full)
            } else {
                Ok(())
            }
        })
    }

    pub fn reloadable(
        base: &RegistryContents,
        patches: RegistryContents,
        validate_loot: impl FnOnce(&RegistryContents) -> io::Result<()>,
    ) -> io::Result<PatchedRegistries> {
        let validate = patches.entries.iter().any(|(id, entries)| {
            !entries.is_empty() && matches!(id.path(), "loot_table" | "predicate" | "item_modifier")
        });
        Self::apply(base, patches, |full| {
            if validate {
                validate_loot(full)
            } else {
                Ok(())
            }
        })
    }
}

pub struct TradeRebalanceRegistries;

impl TradeRebalanceRegistries {
    pub fn world(vanilla: &RegistryContents) -> io::Result<PatchedRegistries> {
        RegistryPatchGenerator::world(
            vanilla,
            RegistryContents::from_canvas("trade_rebalance", RegistryLayer::World)?,
        )
    }

    pub fn reloadable(
        vanilla: &RegistryContents,
        validate_loot: impl FnOnce(&RegistryContents) -> io::Result<()>,
    ) -> io::Result<PatchedRegistries> {
        RegistryPatchGenerator::reloadable(
            vanilla,
            RegistryContents::from_canvas("trade_rebalance", RegistryLayer::Reloadable)?,
            validate_loot,
        )
    }
}

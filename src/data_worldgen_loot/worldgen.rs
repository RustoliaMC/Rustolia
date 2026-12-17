//! Worldgen registries, structure pools, and feature placement construction.

pub mod biome;

use super::{
    BootstrapContext, Error, Identifier, Pack, Registries, Registry, ResourceKey, Result,
    definitions,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub fn vanilla() -> Result<Registries> {
    let base = Registries::default();
    let mut context = BootstrapContext::new(&base);
    for registry in Registry::WORLDGEN {
        context.declare(Identifier::parse(registry.path())?);
    }
    for registry in Registry::WORLDGEN {
        bootstrap_registry(&mut context, registry)?;
    }
    context.finish()
}

/// Registers one vanilla worldgen registry. Declare the other worldgen registries
/// first when their entries will be supplied by later bootstraps.
pub fn bootstrap_registry(context: &mut BootstrapContext<'_>, registry: Registry) -> Result<()> {
    if !Registry::WORLDGEN.contains(&registry) {
        return Err(Error::data(registry.path(), "expected a worldgen registry"));
    }
    context.transaction(|output| {
        output.declare(Identifier::parse(registry.path())?);
        for dependency in dependencies(registry) {
            let dependency = dependency?;
            let key = dependency.key;
            if !dependency.tag
                && Registry::WORLDGEN.iter().any(|registry| {
                    // Density graphs are supplied by the terrain program, outside the provider dump.
                    *registry != Registry::DensityFunction
                        && key.registry.namespace() == "minecraft"
                        && key.registry.path() == registry.path()
                })
            {
                output.reference(key)?;
            }
        }
        for definition in definitions(Pack::Vanilla, registry) {
            let definition = definition?;
            output.register(definition.key, definition.value)?;
        }
        Ok(())
    })
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BootstrapDependency {
    pub key: ResourceKey,
    pub tag: bool,
}

/// Returns the holders requested by the corresponding Canvas bootstrap. External
/// registries and tags are available here for callers assembling a full datapack.
pub fn dependencies(registry: Registry) -> impl Iterator<Item = Result<BootstrapDependency>> {
    const DATA: &str = include_str!("data/worldgen_dependencies.tsv");
    DATA.lines().filter_map(move |record| {
        let (owner, dependency) = record.split_once('\t')?;
        if owner != registry.path() {
            return None;
        }
        Some((|| {
            let (registry, id) = dependency
                .split_once('\t')
                .ok_or_else(|| Error::data(owner, "invalid dependency record"))?;
            let tag = id.starts_with('#');
            let key = ResourceKey::parse(registry, id.strip_prefix('#').unwrap_or(id))?;
            Ok(BootstrapDependency { key, tag })
        })())
    })
}

fn reference(output: &mut BootstrapContext<'_>, registry: Registry, value: &Value) -> Result<()> {
    match value {
        Value::String(id) if !id.starts_with('#') => {
            output.reference(registry.key(id)?)?;
        }
        Value::Array(values) => {
            for child in values {
                reference(output, registry, child)?;
            }
        }
        _ => {}
    }
    Ok(())
}

fn pool_references(output: &mut BootstrapContext<'_>, element: &Value) -> Result<()> {
    reference(output, Registry::ProcessorList, &element["processors"])?;
    reference(output, Registry::PlacedFeature, &element["feature"])?;
    if let Some(children) = element["elements"].as_array() {
        for child in children {
            pool_references(output, child)?;
        }
    }
    Ok(())
}

/// Registers a placed feature and returns its key. A declared feature registry
/// permits a forward reference to its configured feature.
pub fn register_placed_feature(
    context: &mut BootstrapContext<'_>,
    id: &str,
    feature: &str,
    modifiers: Vec<Value>,
) -> Result<ResourceKey> {
    let key = Registry::PlacedFeature.key(id)?;
    let feature = Registry::Feature.key(feature)?;
    let definition = inline_placed_feature(Value::String(feature.id.to_string()), modifiers)?;
    context.transaction(|output| {
        output.reference(feature)?;
        output.register(key, definition)
    })
}

pub fn inline_placed_feature(feature: Value, modifiers: Vec<Value>) -> Result<Value> {
    if let Some(id) = feature.as_str() {
        Identifier::parse(id)?;
    } else if !feature.is_object() {
        return Err(Error::data(
            "placed feature",
            "expected a feature identifier or object",
        ));
    }
    if modifiers
        .iter()
        .any(|modifier| !modifier.get("type").is_some_and(Value::is_string))
    {
        return Err(Error::data(
            "placed feature",
            "each placement modifier must have a type",
        ));
    }
    Ok(json!({ "feature": feature, "placement": modifiers }))
}

/// Builds the weighted count provider from PlacementUtils.countExtra.
pub fn count_extra(count: i32, chance: f32, extra: i32) -> Result<Value> {
    let total = count
        .checked_add(extra)
        .ok_or_else(|| Error::data("placement count", "count overflow"))?;
    let weight = 1.0 / chance;
    if !weight.is_finite()
        || weight < 1.0
        || f64::from(weight) > f64::from(i32::MAX)
        || (weight - weight.trunc()).abs() > 1.0e-5
        || !(0..=4096).contains(&count)
        || !(0..=4096).contains(&total)
    {
        return Err(Error::data(
            "placement count",
            "invalid count or chance cannot be represented as a list weight",
        ));
    }
    Ok(json!({
        "type": "minecraft:count",
        "count": {
            "type": "minecraft:weighted_list",
            "distribution": [{"data": count, "weight": weight as i32 - 1}, {"data": total, "weight": 1}]
        }
    }))
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct NoiseParameters {
    pub base_octave: i32,
    #[serde(default = "one_octave", skip_serializing_if = "is_one_octave")]
    pub octave_count: u32,
    #[serde(default = "one_amplitude", skip_serializing_if = "is_one_amplitude")]
    pub base_amplitude: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub amplitude_modifiers: Vec<f64>,
}

const fn one_octave() -> u32 {
    1
}
const fn one_amplitude() -> f64 {
    1.0
}
fn is_one_octave(value: &u32) -> bool {
    *value == 1
}
fn is_one_amplitude(value: &f64) -> bool {
    *value == 1.0
}

impl NoiseParameters {
    /// Reproduces the NormalNoise.createParity normalization used by NoiseData.
    pub fn parity(base_octave: i32, amplitudes: &[f64]) -> Result<Self> {
        if !(-32..=32).contains(&base_octave)
            || !(1..=32).contains(&amplitudes.len())
            || amplitudes.iter().any(|a| !(0.0..=1_000_000.0).contains(a))
        {
            return Err(Error::data(
                "noise parameters",
                "invalid octave or amplitude",
            ));
        }

        let count = amplitudes.len() as i32;
        let mut amplitude = 0.5_f64.powi(1 - count) / (0.5_f64.powi(-count) - 1.0);
        let (mut sum, mut compensation, mut variance) = (0.0, 0.0, 0.0);
        let (mut first, mut last) = (None, 0);
        for (index, &modifier) in amplitudes.iter().enumerate() {
            if modifier != 0.0 {
                let modified = amplitude * modifier;
                // Java DoubleStream.sum uses compensated summation.
                let adjusted = modified - compensation;
                let next = sum + adjusted;
                compensation = (next - sum) - adjusted;
                sum = next;
                let deviation = 0.2702247831245211 * modified;
                variance += deviation * deviation;
                first.get_or_insert(index);
                last = index;
            }
            amplitude *= 0.5;
        }
        let base_amplitude = if let Some(first) = first {
            let new_factor =
                (sum - compensation) * (1.0 / 3.0) / (variance.sqrt() * 2.0_f64.sqrt());
            let old_factor = 0.5 * (1.0 / 3.0) / (0.1 * (1.0 + 1.0 / (last - first + 1) as f64));
            old_factor / new_factor
        } else {
            1.0
        };
        if !(f64::from(1.0e-5_f32)..=1_000_000.0).contains(&base_amplitude) {
            return Err(Error::data(
                "noise parameters",
                "invalid normalized base amplitude",
            ));
        }
        let amplitude_modifiers = if amplitudes.iter().all(|a| *a == 1.0) {
            Vec::new()
        } else {
            amplitudes.to_vec()
        };
        Ok(Self {
            base_octave,
            octave_count: count as u32,
            base_amplitude,
            amplitude_modifiers,
        })
    }
}

/// A weighted entry in a rigid or terrain-matching structure template pool.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WeightedPoolElement {
    pub element: Value,
    pub weight: u16,
}

/// The fallback holder may point to a declared pool that will be registered later.
/// Canvas's empty pool uses itself as its fallback.
pub fn register_pool(
    context: &mut BootstrapContext<'_>,
    id: &str,
    fallback: &str,
    elements: Vec<WeightedPoolElement>,
) -> Result<ResourceKey> {
    let key = Registry::TemplatePool.key(id)?;
    let fallback = Registry::TemplatePool.key(fallback)?;
    for entry in &elements {
        if !(1..=150).contains(&entry.weight)
            || !entry
                .element
                .get("element_type")
                .is_some_and(Value::is_string)
        {
            return Err(Error::data(
                &key,
                "pool element must have a type and weight between 1 and 150",
            ));
        }
    }
    context.transaction(|output| {
        for entry in &elements {
            pool_references(output, &entry.element)?;
        }
        let fallback = output.reference(fallback)?;
        output.register(
            key,
            json!({"fallback": fallback.id.to_string(), "elements": elements}),
        )
    })
}

pub fn register_processor_list(
    context: &mut BootstrapContext<'_>,
    id: &str,
    processors: Vec<Value>,
) -> Result<ResourceKey> {
    let key = Registry::ProcessorList.key(id)?;
    for processor in &processors {
        let kind = processor
            .get("processor_type")
            .and_then(Value::as_str)
            .ok_or_else(|| Error::data(&key, "processor must specify its type"))?;
        Identifier::parse(kind)?;
    }
    context.register(key, json!({"processors": processors}))
}

/// Creates a block-state material rule, including a state with explicit properties.
pub fn state_rule(state: Value) -> Result<Value> {
    let id = state
        .as_str()
        .or_else(|| state.get("id").and_then(Value::as_str))
        .ok_or_else(|| Error::data("material rule", "expected a block identifier or state"))?;
    Identifier::parse(id)?;
    Ok(json!({"type": "minecraft:block", "result_state": state}))
}

pub fn air_rule() -> Value {
    json!({"type": "minecraft:block", "result_state": "minecraft:air"})
}

use std::collections::BTreeMap;
use std::sync::Arc;

use super::modifier::{AttributeModifier, ModifierArgument};
use super::{
    AttributeValue, BlockPosition, CodecError, Entry, EnvironmentAttribute,
    EnvironmentAttributeMap, Position, SpatialAttributeInterpolator,
};

pub trait EnvironmentAttributeReader {
    fn get_dimension_value(&mut self, attribute: &EnvironmentAttribute) -> AttributeValue;

    fn get_value(
        &mut self,
        attribute: &EnvironmentAttribute,
        position: Position,
        biome_interpolator: Option<&SpatialAttributeInterpolator>,
    ) -> AttributeValue;

    fn get_block_value(
        &mut self,
        attribute: &EnvironmentAttribute,
        position: BlockPosition,
    ) -> AttributeValue {
        self.get_value(
            attribute,
            position.map(|coordinate| f64::from(coordinate) + 0.5),
            None,
        )
    }

    fn get_loot_value(
        &mut self,
        attribute: &EnvironmentAttribute,
        origin: Option<Position>,
    ) -> AttributeValue {
        if attribute.positional {
            match origin {
                Some(position) => self.get_value(attribute, position, None),
                None => attribute.default_value(),
            }
        } else {
            self.get_dimension_value(attribute)
        }
    }
}

#[derive(Default)]
pub struct EmptyAttributeReader;

impl EnvironmentAttributeReader for EmptyAttributeReader {
    fn get_dimension_value(&mut self, attribute: &EnvironmentAttribute) -> AttributeValue {
        attribute.default_value()
    }

    fn get_value(
        &mut self,
        attribute: &EnvironmentAttribute,
        _position: Position,
        _biome_interpolator: Option<&SpatialAttributeInterpolator>,
    ) -> AttributeValue {
        attribute.default_value()
    }
}

/// World-facing biome queries. Noise samples take block positions or quart indices as indicated.
pub trait BiomeAccess: Send + Sync {
    fn biome_at_block(&self, position: BlockPosition) -> Arc<EnvironmentAttributeMap>;
    fn noise_biome_at_position(&self, position: Position) -> Arc<EnvironmentAttributeMap>;
    fn noise_biome_at_quart(&self, position: BlockPosition) -> Arc<EnvironmentAttributeMap>;
}

type ConstantFn = dyn Fn(AttributeValue) -> AttributeValue + Send + Sync;
type PositionalFn = dyn Fn(AttributeValue, Position, Option<&SpatialAttributeInterpolator>) -> AttributeValue
    + Send
    + Sync;
type TemporalFn = dyn FnMut(AttributeValue, i32) -> AttributeValue + Send;
type TemporalFactory = dyn Fn() -> Box<TemporalFn> + Send + Sync;

pub struct TimeBasedLayer {
    factory: Arc<TemporalFactory>,
    sample: Box<TemporalFn>,
}

impl TimeBasedLayer {
    pub fn new<F, S>(factory: F) -> Self
    where
        F: Fn() -> S + Send + Sync + 'static,
        S: FnMut(AttributeValue, i32) -> AttributeValue + Send + 'static,
    {
        let factory: Arc<TemporalFactory> = Arc::new(move || Box::new(factory()));
        Self {
            sample: factory(),
            factory,
        }
    }
}

impl Clone for TimeBasedLayer {
    fn clone(&self) -> Self {
        Self {
            factory: Arc::clone(&self.factory),
            sample: (self.factory)(),
        }
    }
}

#[derive(Clone)]
pub enum EnvironmentAttributeLayer {
    Constant(Arc<ConstantFn>),
    Positional(Arc<PositionalFn>),
    TimeBased(TimeBasedLayer),
}

pub struct ValueSampler {
    attribute: &'static EnvironmentAttribute,
    base_value: AttributeValue,
    layers: Vec<EnvironmentAttributeLayer>,
    affected_by_position: bool,
    cached_tick_value: Option<AttributeValue>,
    cache_tick_id: i32,
}

impl ValueSampler {
    fn bake(
        attribute: &'static EnvironmentAttribute,
        mut layers: Vec<EnvironmentAttributeLayer>,
    ) -> Self {
        let mut base_value = attribute.default_value();
        let leading_constants = layers
            .iter()
            .take_while(|layer| matches!(layer, EnvironmentAttributeLayer::Constant(_)))
            .count();
        for layer in layers.drain(..leading_constants) {
            if let EnvironmentAttributeLayer::Constant(apply) = layer {
                base_value = apply(base_value);
            }
        }
        let affected_by_position = layers
            .iter()
            .any(|layer| matches!(layer, EnvironmentAttributeLayer::Positional(_)));
        Self {
            attribute,
            base_value,
            layers,
            affected_by_position,
            cached_tick_value: None,
            cache_tick_id: 0,
        }
    }

    pub fn copy(&self) -> Self {
        Self {
            attribute: self.attribute,
            base_value: self.base_value.clone(),
            layers: self.layers.clone(),
            affected_by_position: self.affected_by_position,
            cached_tick_value: None,
            cache_tick_id: 0,
        }
    }

    pub fn invalidate_tick_cache(&mut self) {
        self.cached_tick_value = None;
        self.cache_tick_id = self.cache_tick_id.wrapping_add(1);
    }

    pub fn get_dimension_value(&mut self) -> AttributeValue {
        if let Some(value) = &self.cached_tick_value {
            return value.clone();
        }
        let value = self.compute(None, None);
        self.cached_tick_value = Some(value.clone());
        value
    }

    pub fn get_value(
        &mut self,
        position: Position,
        biome_interpolator: Option<&SpatialAttributeInterpolator>,
    ) -> AttributeValue {
        if self.affected_by_position {
            self.compute(Some(position), biome_interpolator)
        } else {
            self.get_dimension_value()
        }
    }

    fn compute(
        &mut self,
        position: Option<Position>,
        biome_interpolator: Option<&SpatialAttributeInterpolator>,
    ) -> AttributeValue {
        let mut value = self.base_value.clone();
        for layer in &mut self.layers {
            value = match layer {
                EnvironmentAttributeLayer::Constant(apply) => apply(value),
                EnvironmentAttributeLayer::TimeBased(layer) => {
                    (layer.sample)(value, self.cache_tick_id)
                }
                EnvironmentAttributeLayer::Positional(apply) => match position {
                    Some(position) => apply(value, position, biome_interpolator),
                    None => value,
                },
            };
        }
        self.attribute.sanitize_value(value)
    }
}

#[derive(Default)]
pub struct EnvironmentAttributeSystem {
    samplers: BTreeMap<&'static str, ValueSampler>,
}

impl EnvironmentAttributeSystem {
    pub fn builder() -> EnvironmentAttributeSystemBuilder {
        EnvironmentAttributeSystemBuilder::default()
    }

    /// Creates an independent sampler set for a region or the global tick.
    pub fn copy_for_region(&self) -> Self {
        Self {
            samplers: self
                .samplers
                .iter()
                .map(|(&key, sampler)| (key, sampler.copy()))
                .collect(),
        }
    }

    pub fn invalidate_tick_cache(&mut self) {
        for sampler in self.samplers.values_mut() {
            sampler.invalidate_tick_cache();
        }
    }

    pub fn get_constant_base_value(&self, attribute: &EnvironmentAttribute) -> AttributeValue {
        match self
            .samplers
            .get(attribute.key)
            .filter(|sampler| std::ptr::eq(sampler.attribute, attribute))
        {
            Some(sampler) => sampler.base_value.clone(),
            None => attribute.default_value(),
        }
    }

    pub fn is_affected_by_position(&self, attribute: &EnvironmentAttribute) -> bool {
        self.samplers.get(attribute.key).is_some_and(|sampler| {
            std::ptr::eq(sampler.attribute, attribute) && sampler.affected_by_position
        })
    }

    fn sampler(&mut self, attribute: &EnvironmentAttribute) -> Option<&mut ValueSampler> {
        self.samplers
            .get_mut(attribute.key)
            .filter(|sampler| std::ptr::eq(sampler.attribute, attribute))
    }
}

impl EnvironmentAttributeReader for EnvironmentAttributeSystem {
    fn get_dimension_value(&mut self, attribute: &EnvironmentAttribute) -> AttributeValue {
        self.sampler(attribute).map_or_else(
            || attribute.default_value(),
            ValueSampler::get_dimension_value,
        )
    }

    fn get_value(
        &mut self,
        attribute: &EnvironmentAttribute,
        position: Position,
        biome_interpolator: Option<&SpatialAttributeInterpolator>,
    ) -> AttributeValue {
        self.sampler(attribute).map_or_else(
            || attribute.default_value(),
            |sampler| sampler.get_value(position, biome_interpolator),
        )
    }
}

#[derive(Default)]
pub struct EnvironmentAttributeSystemBuilder {
    layers: BTreeMap<
        &'static str,
        (
            &'static EnvironmentAttribute,
            Vec<EnvironmentAttributeLayer>,
        ),
    >,
}

impl EnvironmentAttributeSystemBuilder {
    pub fn add_layer(
        &mut self,
        attribute: &'static EnvironmentAttribute,
        layer: EnvironmentAttributeLayer,
    ) -> &mut Self {
        let (existing, layers) = self
            .layers
            .entry(attribute.key)
            .or_insert_with(|| (attribute, Vec::new()));
        assert!(
            std::ptr::eq(*existing, attribute),
            "duplicate attribute key {}",
            attribute.key
        );
        layers.push(layer);
        self
    }

    pub fn add_constant_layer(&mut self, map: &EnvironmentAttributeMap) -> &mut Self {
        for entry in map.entries() {
            let entry = entry.clone();
            self.add_constant(entry.attribute(), move |base| entry.apply_modifier(base));
        }
        self
    }

    pub fn add_constant(
        &mut self,
        attribute: &'static EnvironmentAttribute,
        apply: impl Fn(AttributeValue) -> AttributeValue + Send + Sync + 'static,
    ) -> &mut Self {
        self.add_layer(
            attribute,
            EnvironmentAttributeLayer::Constant(Arc::new(apply)),
        )
    }

    pub fn add_positional_layer(
        &mut self,
        attribute: &'static EnvironmentAttribute,
        apply: impl Fn(
            AttributeValue,
            Position,
            Option<&SpatialAttributeInterpolator>,
        ) -> AttributeValue
        + Send
        + Sync
        + 'static,
    ) -> &mut Self {
        self.add_layer(
            attribute,
            EnvironmentAttributeLayer::Positional(Arc::new(apply)),
        )
    }

    pub fn add_time_based_layer(
        &mut self,
        attribute: &'static EnvironmentAttribute,
        apply: impl Fn(AttributeValue, i32) -> AttributeValue + Send + Sync + Clone + 'static,
    ) -> &mut Self {
        self.add_layer(
            attribute,
            EnvironmentAttributeLayer::TimeBased(TimeBasedLayer::new(move || apply.clone())),
        )
    }

    pub fn add_biome_layers<'a>(
        &mut self,
        maps: impl IntoIterator<Item = &'a EnvironmentAttributeMap>,
        biomes: Arc<dyn BiomeAccess>,
    ) -> &mut Self {
        let attributes: BTreeMap<_, _> = maps
            .into_iter()
            .flat_map(EnvironmentAttributeMap::attributes)
            .map(|attribute| (attribute.key, attribute))
            .collect();
        for attribute in attributes.into_values() {
            let biomes = Arc::clone(&biomes);
            self.add_positional_layer(attribute, move |base, position, interpolator| {
                if let Some(interpolator) =
                    interpolator.filter(|_| attribute.spatially_interpolated)
                {
                    return interpolator.apply_attribute_layer(attribute, base);
                }
                let map = if attribute.full_resolution_biomes {
                    biomes.biome_at_block(position.map(|coordinate| coordinate.floor() as i32))
                } else {
                    biomes.noise_biome_at_position(position)
                };
                map.apply_modifier(attribute, base)
            });
        }
        self
    }

    pub fn add_static_layers<'a>(
        &mut self,
        dimension: &EnvironmentAttributeMap,
        biome_maps: impl IntoIterator<Item = &'a EnvironmentAttributeMap>,
        biomes: Arc<dyn BiomeAccess>,
    ) -> &mut Self {
        self.add_constant_layer(dimension)
            .add_biome_layers(biome_maps, biomes)
    }

    /// The adapter samples a baked keyframe track against its world clock.
    /// Each region caches the argument for the current tick and applies it to each position.
    pub fn add_timeline_track(
        &mut self,
        attribute: &'static EnvironmentAttribute,
        modifier: AttributeModifier,
        sample_argument: impl Fn() -> ModifierArgument + Send + Sync + 'static,
    ) -> Result<&mut Self, CodecError> {
        if !attribute.attribute_type.allows_modifier(modifier) {
            return Err(CodecError::new(format!(
                "invalid timeline modifier for {}",
                attribute.key
            )));
        }
        let sample_argument = Arc::new(sample_argument);
        let layer = TimeBasedLayer::new(move || {
            let sample_argument = Arc::clone(&sample_argument);
            let mut cached: Option<(i32, Entry)> = None;
            move |base, tick| {
                let entry = match &mut cached {
                    Some((cached_tick, entry)) if *cached_tick == tick => entry,
                    cached => {
                        let entry = Entry::new(attribute, modifier, sample_argument())
                            .expect("timeline supplied an argument of the wrong type");
                        &mut cached.insert((tick, entry)).1
                    }
                };
                entry.apply_modifier(base)
            }
        });
        Ok(self.add_layer(attribute, EnvironmentAttributeLayer::TimeBased(layer)))
    }

    pub fn build(self) -> EnvironmentAttributeSystem {
        EnvironmentAttributeSystem {
            samplers: self
                .layers
                .into_iter()
                .map(|(key, (attribute, layers))| (key, ValueSampler::bake(attribute, layers)))
                .collect(),
        }
    }
}

use std::collections::BTreeMap;
use std::sync::Arc;

use super::{
    AttributeValue, BiomeAccess, EnvironmentAttribute, EnvironmentAttributeMap,
    EnvironmentAttributeReader, Position,
};

pub struct GaussianSampler;

impl GaussianSampler {
    pub const RADIUS: i32 = 2;
    pub const BREADTH: usize = 6;
    pub const KERNEL: [f64; 7] = [0.0, 1.0, 4.0, 6.0, 4.0, 1.0, 0.0];

    pub fn sample<V>(
        position: Position,
        mut sampler: impl FnMut(i32, i32, i32) -> V,
        mut accumulator: impl FnMut(f64, V),
    ) {
        let position = position.map(|coordinate| coordinate - 0.5);
        let integral = position.map(|coordinate| coordinate.floor() as i32);
        let weights: [[f64; Self::BREADTH]; 3] = std::array::from_fn(|axis| {
            let relative = position[axis] - f64::from(integral[axis]);
            std::array::from_fn(|index| {
                let from = Self::KERNEL[index + 1];
                from + relative * (Self::KERNEL[index] - from)
            })
        });
        let coordinate = |axis: usize, step: usize| {
            integral[axis]
                .wrapping_sub(Self::RADIUS)
                .wrapping_add(step as i32)
        };

        for (z, &weight_z) in weights[2].iter().enumerate() {
            let sample_z = coordinate(2, z);
            for (x, &weight_x) in weights[0].iter().enumerate() {
                let sample_x = coordinate(0, x);
                for (y, &weight_y) in weights[1].iter().enumerate() {
                    let value = sampler(sample_x, coordinate(1, y), sample_z);
                    accumulator(weight_x * weight_y * weight_z, value);
                }
            }
        }
    }
}

#[derive(Default)]
pub struct SpatialAttributeInterpolator {
    sources: Vec<(Arc<EnvironmentAttributeMap>, f64)>,
}

impl SpatialAttributeInterpolator {
    pub fn clear(&mut self) {
        self.sources.clear();
    }

    /// Each biome must reuse its map allocation across samples so weights combine by source.
    pub fn accumulate(
        &mut self,
        weight: f64,
        attributes: Arc<EnvironmentAttributeMap>,
    ) -> &mut Self {
        if let Some((_, previous_weight)) = self
            .sources
            .iter_mut()
            .find(|(source, _)| Arc::ptr_eq(source, &attributes))
        {
            *previous_weight += weight;
        } else {
            self.sources.push((attributes, weight));
        }
        self
    }

    pub fn apply_attribute_layer(
        &self,
        attribute: &EnvironmentAttribute,
        base: AttributeValue,
    ) -> AttributeValue {
        let Some(((first, weight), remaining)) = self.sources.split_first() else {
            return base;
        };
        if remaining.is_empty() {
            return first.apply_modifier(attribute, base);
        }

        let mut accumulated_weight = *weight;
        let mut result = first.apply_modifier(attribute, base.clone());
        for (source, source_weight) in remaining {
            let source_value = source.apply_modifier(attribute, base.clone());
            accumulated_weight += source_weight;
            result = attribute.attribute_type.spatial_lerp(
                (source_weight / accumulated_weight) as f32,
                result,
                source_value,
            );
        }
        result
    }
}

struct ValueProbe {
    last_value: AttributeValue,
    new_value: Option<AttributeValue>,
}

#[derive(Default)]
pub struct EnvironmentAttributeProbe {
    position: Option<Position>,
    values: BTreeMap<&'static str, ValueProbe>,
    biome_interpolator: SpatialAttributeInterpolator,
}

impl EnvironmentAttributeProbe {
    pub fn reset(&mut self) {
        self.position = None;
        self.values.clear();
        self.biome_interpolator.clear();
    }

    pub fn tick(&mut self, position: Position, biomes: &dyn BiomeAccess) {
        self.position = Some(position);
        self.values.retain(|_, value| {
            if let Some(new_value) = value.new_value.take() {
                value.last_value = new_value;
                true
            } else {
                false
            }
        });
        self.biome_interpolator.clear();
        GaussianSampler::sample(
            position.map(|coordinate| coordinate * 0.25),
            |x, y, z| biomes.noise_biome_at_quart([x, y, z]),
            |weight, attributes| {
                self.biome_interpolator.accumulate(weight, attributes);
            },
        );
    }

    pub fn get_value(
        &mut self,
        reader: &mut dyn EnvironmentAttributeReader,
        attribute: &EnvironmentAttribute,
        partial_ticks: f32,
    ) -> AttributeValue {
        let mut sample = || match self.position {
            Some(position) => reader.get_value(attribute, position, Some(&self.biome_interpolator)),
            None => attribute.default_value(),
        };
        let probe = self.values.entry(attribute.key).or_insert_with(|| {
            let value = sample();
            ValueProbe {
                last_value: value.clone(),
                new_value: Some(value),
            }
        });
        let new_value = probe.new_value.get_or_insert_with(sample);
        attribute.attribute_type.partial_tick_lerp(
            partial_ticks,
            probe.last_value.clone(),
            new_value.clone(),
        )
    }
}

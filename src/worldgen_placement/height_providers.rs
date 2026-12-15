//! Height provider dispatch, codecs, and sampling.

use super::anchor::{GenerationHeight, VerticalAnchor};
use super::codec::*;
use crate::random::RandomSource;
use crate::value_providers::{Weighted, WeightedList};
use serde_json::{Value, json};
use std::io;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeightProviderType {
    Constant,
    Uniform,
    BiasedToBottom,
    VeryBiasedToBottom,
    Trapezoid,
    WeightedList,
}

impl HeightProviderType {
    pub const fn id(self) -> &'static str {
        match self {
            Self::Constant => "minecraft:constant",
            Self::Uniform => "minecraft:uniform",
            Self::BiasedToBottom => "minecraft:biased_to_bottom",
            Self::VeryBiasedToBottom => "minecraft:very_biased_to_bottom",
            Self::Trapezoid => "minecraft:trapezoid",
            Self::WeightedList => "minecraft:weighted_list",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HeightRange {
    pub min_inclusive: VerticalAnchor,
    pub max_inclusive: VerticalAnchor,
}

impl HeightRange {
    fn from_fields(fields: &Fields) -> io::Result<Self> {
        Ok(Self {
            min_inclusive: VerticalAnchor::from_json(field(fields, "min_inclusive")?)?,
            max_inclusive: VerticalAnchor::from_json(field(fields, "max_inclusive")?)?,
        })
    }

    fn resolve(self, context: GenerationHeight) -> (i32, i32) {
        (
            self.min_inclusive.resolve(context),
            self.max_inclusive.resolve(context),
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum HeightProvider {
    Constant(VerticalAnchor),
    Uniform(HeightRange),
    BiasedToBottom { range: HeightRange, inner: i32 },
    VeryBiasedToBottom { range: HeightRange, inner: i32 },
    Trapezoid { range: HeightRange, plateau: i32 },
    WeightedList(WeightedList<HeightProvider>),
}

impl HeightProvider {
    pub const fn provider_type(&self) -> HeightProviderType {
        match self {
            Self::Constant(_) => HeightProviderType::Constant,
            Self::Uniform(_) => HeightProviderType::Uniform,
            Self::BiasedToBottom { .. } => HeightProviderType::BiasedToBottom,
            Self::VeryBiasedToBottom { .. } => HeightProviderType::VeryBiasedToBottom,
            Self::Trapezoid { .. } => HeightProviderType::Trapezoid,
            Self::WeightedList(_) => HeightProviderType::WeightedList,
        }
    }

    pub fn from_json(value: &Value) -> io::Result<Self> {
        if let Ok(anchor) = VerticalAnchor::from_json(value) {
            return Ok(Self::Constant(anchor));
        }
        let fields = object(value)?;
        let id = dispatch(fields)?;
        match id.as_str() {
            "minecraft:constant" => Ok(Self::Constant(VerticalAnchor::from_json(field(
                fields, "value",
            )?)?)),
            "minecraft:uniform" => Ok(Self::Uniform(HeightRange::from_fields(fields)?)),
            "minecraft:biased_to_bottom" | "minecraft:very_biased_to_bottom" => {
                let range = HeightRange::from_fields(fields)?;
                let inner = optional(fields, "inner", 1, |v| int_in(v, 1, i32::MAX))?;
                if id == "minecraft:biased_to_bottom" {
                    Ok(Self::BiasedToBottom { range, inner })
                } else {
                    Ok(Self::VeryBiasedToBottom { range, inner })
                }
            }
            "minecraft:trapezoid" => Ok(Self::Trapezoid {
                range: HeightRange::from_fields(fields)?,
                plateau: optional(fields, "plateau", 0, integer)?,
            }),
            "minecraft:weighted_list" => {
                let entries = list(field(fields, "distribution")?)?
                    .iter()
                    .map(|entry| {
                        let entry = object(entry)?;
                        Weighted::new(
                            Self::from_json(field(entry, "data")?)?,
                            integer(field(entry, "weight")?)?,
                        )
                    })
                    .collect::<io::Result<Vec<_>>>()?;
                Ok(Self::WeightedList(WeightedList::new(entries)?))
            }
            id => Err(invalid(format!("unknown height provider {id}"))),
        }
    }

    pub fn to_json(&self) -> Value {
        let id = self.provider_type().id();
        let (range, parameter) = match self {
            Self::Constant(value) => return value.to_json(),
            Self::Uniform(range) => (range, None),
            Self::BiasedToBottom { range, inner } | Self::VeryBiasedToBottom { range, inner } => {
                (range, (*inner != 1).then_some(("inner", *inner)))
            }
            Self::Trapezoid { range, plateau } => {
                (range, (*plateau != 0).then_some(("plateau", *plateau)))
            }
            Self::WeightedList(distribution) => {
                let entries = distribution
                    .unwrap()
                    .iter()
                    .map(|entry| {
                        json!({
                            "data": entry.value.to_json(), "weight": entry.weight
                        })
                    })
                    .collect();
                return typed(id, [("distribution", Value::Array(entries))]);
            }
        };
        typed(
            id,
            [
                ("min_inclusive", range.min_inclusive.to_json()),
                ("max_inclusive", range.max_inclusive.to_json()),
            ]
            .into_iter()
            .chain(parameter.map(|(name, value)| (name, json!(value)))),
        )
    }

    pub fn sample(&self, random: &mut impl RandomSource, context: GenerationHeight) -> i32 {
        match *self {
            Self::Constant(value) => value.resolve(context),
            Self::Uniform(range) => {
                let (min, max) = range.resolve(context);
                if min > max {
                    min
                } else {
                    random.next_int_inclusive(min, max)
                }
            }
            Self::BiasedToBottom { range, inner } => {
                let (min, max) = range.resolve(context);
                let bound = biased_bound(min, max, inner);
                if inner <= 0 || bound <= 0 {
                    return min;
                }
                let limit = random.next_bounded(bound);
                min.wrapping_add(random.next_bounded(limit.wrapping_add(inner)))
            }
            Self::VeryBiasedToBottom { range, inner } => {
                let (min, max) = range.resolve(context);
                if inner <= 0 || biased_bound(min, max, inner) <= 0 {
                    return min;
                }
                let upper = next_int(random, min.wrapping_add(inner), max);
                let biased_upper = next_int(random, min, upper.wrapping_sub(1));
                next_int(
                    random,
                    min,
                    biased_upper.wrapping_sub(1).wrapping_add(inner),
                )
            }
            Self::Trapezoid { range, plateau } => {
                let (min, max) = range.resolve(context);
                if min > max {
                    return min;
                }
                let span = max.wrapping_sub(min);
                if plateau >= span {
                    return random.next_int_inclusive(min, max);
                }
                let plateau_start = span.wrapping_sub(plateau) / 2;
                let plateau_end = span.wrapping_sub(plateau_start);
                min.wrapping_add(random.next_int_inclusive(0, plateau_end))
                    .wrapping_add(random.next_int_inclusive(0, plateau_start))
            }
            Self::WeightedList(ref distribution) => distribution
                .get_random_or_throw(random)
                .sample(random, context),
        }
    }
}

fn biased_bound(min: i32, max: i32, inner: i32) -> i32 {
    max.wrapping_sub(min).wrapping_sub(inner).wrapping_add(1)
}

// Mth.nextInt skips the draw for equal or reversed bounds.
fn next_int(random: &mut impl RandomSource, min: i32, max: i32) -> i32 {
    if min >= max {
        min
    } else {
        random.next_int_inclusive(min, max)
    }
}

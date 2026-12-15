//! Float value providers matching `net.minecraft.util.valueproviders`.

use super::{clamp_f32, invalid, normal, read_f32, read_object, read_type};
use crate::random::RandomSource;
use serde_json::{Map, Value, json};
use std::fmt;
use std::io;

pub trait SampledFloat {
    fn sample(&self, random: &mut impl RandomSource) -> f32;
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ConstantFloat {
    value: f32,
}

impl ConstantFloat {
    pub const ZERO: Self = Self { value: 0.0 };

    pub fn of(value: f32) -> Self {
        if value == 0.0 {
            Self::ZERO
        } else {
            Self { value }
        }
    }

    pub const fn value(self) -> f32 {
        self.value
    }

    pub const fn min(self) -> f32 {
        self.value
    }

    pub const fn max(self) -> f32 {
        self.value
    }

    pub fn from_json(object: &Map<String, Value>) -> io::Result<Self> {
        Ok(Self::of(read_f32(object, "value")?))
    }

    pub fn to_json(self) -> Value {
        json!({ "type": "minecraft:constant", "value": self.value })
    }
}

impl SampledFloat for ConstantFloat {
    fn sample(&self, _random: &mut impl RandomSource) -> f32 {
        self.value
    }
}

impl fmt::Display for ConstantFloat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UniformFloat {
    min: f32,
    max: f32,
}

impl UniformFloat {
    pub fn of(min: f32, max: f32) -> io::Result<Self> {
        if max <= min {
            return Err(invalid(format!(
                "Max must be larger than min, min: {min}, max: {max}"
            )));
        }
        Ok(Self { min, max })
    }

    pub const fn min(self) -> f32 {
        self.min
    }

    pub const fn max(self) -> f32 {
        self.max
    }

    pub fn from_json(object: &Map<String, Value>) -> io::Result<Self> {
        Self::of(
            read_f32(object, "min_inclusive")?,
            read_f32(object, "max_exclusive")?,
        )
    }

    pub fn to_json(self) -> Value {
        json!({
            "type": "minecraft:uniform",
            "min_inclusive": self.min,
            "max_exclusive": self.max,
        })
    }
}

impl SampledFloat for UniformFloat {
    fn sample(&self, random: &mut impl RandomSource) -> f32 {
        random.next_float() * (self.max - self.min) + self.min
    }
}

impl fmt::Display for UniformFloat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}-{}]", self.min, self.max)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClampedNormalFloat {
    mean: f32,
    deviation: f32,
    min: f32,
    max: f32,
}

impl ClampedNormalFloat {
    pub fn of(mean: f32, deviation: f32, min: f32, max: f32) -> io::Result<Self> {
        if max < min {
            return Err(invalid(format!(
                "Max must be larger than min: [{min}, {max}]"
            )));
        }
        Ok(Self {
            mean,
            deviation,
            min,
            max,
        })
    }

    pub const fn mean(self) -> f32 {
        self.mean
    }

    pub const fn deviation(self) -> f32 {
        self.deviation
    }

    pub const fn min(self) -> f32 {
        self.min
    }

    pub const fn max(self) -> f32 {
        self.max
    }

    pub fn sample_with(
        random: &mut impl RandomSource,
        mean: f32,
        deviation: f32,
        min: f32,
        max: f32,
    ) -> f32 {
        clamp_f32(normal(random, mean, deviation), min, max)
    }

    pub fn from_json(object: &Map<String, Value>) -> io::Result<Self> {
        Self::of(
            read_f32(object, "mean")?,
            read_f32(object, "deviation")?,
            read_f32(object, "min")?,
            read_f32(object, "max")?,
        )
    }

    pub fn to_json(self) -> Value {
        json!({
            "type": "minecraft:clamped_normal",
            "mean": self.mean,
            "deviation": self.deviation,
            "min": self.min,
            "max": self.max,
        })
    }
}

impl SampledFloat for ClampedNormalFloat {
    fn sample(&self, random: &mut impl RandomSource) -> f32 {
        Self::sample_with(random, self.mean, self.deviation, self.min, self.max)
    }
}

impl fmt::Display for ClampedNormalFloat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "normal({}, {}) in [{}-{}]",
            self.mean, self.deviation, self.min, self.max
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrapezoidFloat {
    min: f32,
    max: f32,
    plateau: f32,
}

impl TrapezoidFloat {
    pub fn of(min: f32, max: f32, plateau: f32) -> io::Result<Self> {
        if max < min {
            return Err(invalid(format!(
                "Max must be larger than min: [{min}, {max}]"
            )));
        }
        if plateau > max - min {
            return Err(invalid(format!(
                "Plateau can at most be the full span: [{min}, {max}]"
            )));
        }
        Ok(Self { min, max, plateau })
    }

    pub const fn min(self) -> f32 {
        self.min
    }

    pub const fn max(self) -> f32 {
        self.max
    }

    pub const fn plateau(self) -> f32 {
        self.plateau
    }

    pub fn from_json(object: &Map<String, Value>) -> io::Result<Self> {
        Self::of(
            read_f32(object, "min")?,
            read_f32(object, "max")?,
            read_f32(object, "plateau")?,
        )
    }

    pub fn to_json(self) -> Value {
        json!({
            "type": "minecraft:trapezoid",
            "min": self.min,
            "max": self.max,
            "plateau": self.plateau,
        })
    }
}

impl SampledFloat for TrapezoidFloat {
    fn sample(&self, random: &mut impl RandomSource) -> f32 {
        let range = self.max - self.min;
        let plateau_start = (range - self.plateau) / 2.0;
        let plateau_end = range - plateau_start;
        self.min + random.next_float() * plateau_end + random.next_float() * plateau_start
    }
}

impl fmt::Display for TrapezoidFloat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "trapezoid({}) in [{}-{}]",
            self.plateau, self.min, self.max
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum FloatProvider {
    Constant(ConstantFloat),
    Uniform(UniformFloat),
    ClampedNormal(ClampedNormalFloat),
    Trapezoid(TrapezoidFloat),
}

impl FloatProvider {
    pub const fn min(self) -> f32 {
        match self {
            Self::Constant(p) => p.min(),
            Self::Uniform(p) => p.min(),
            Self::ClampedNormal(p) => p.min(),
            Self::Trapezoid(p) => p.min(),
        }
    }

    pub const fn max(self) -> f32 {
        match self {
            Self::Constant(p) => p.max(),
            Self::Uniform(p) => p.max(),
            Self::ClampedNormal(p) => p.max(),
            Self::Trapezoid(p) => p.max(),
        }
    }

    pub const fn type_id(self) -> &'static str {
        match self {
            Self::Constant(_) => "minecraft:constant",
            Self::Uniform(_) => "minecraft:uniform",
            Self::ClampedNormal(_) => "minecraft:clamped_normal",
            Self::Trapezoid(_) => "minecraft:trapezoid",
        }
    }
}

impl SampledFloat for FloatProvider {
    fn sample(&self, random: &mut impl RandomSource) -> f32 {
        match self {
            Self::Constant(p) => p.sample(random),
            Self::Uniform(p) => p.sample(random),
            Self::ClampedNormal(p) => p.sample(random),
            Self::Trapezoid(p) => p.sample(random),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MultipliedFloats<T: SampledFloat = FloatProvider> {
    values: Vec<T>,
}

impl<T: SampledFloat> MultipliedFloats<T> {
    pub fn new(values: Vec<T>) -> Self {
        Self { values }
    }

    pub fn values(&self) -> &[T] {
        &self.values
    }
}

impl<T: SampledFloat> SampledFloat for MultipliedFloats<T> {
    fn sample(&self, random: &mut impl RandomSource) -> f32 {
        let mut result = 1.0_f32;
        for value in &self.values {
            result *= value.sample(random);
        }
        result
    }
}

pub struct FloatProviders;

impl FloatProviders {
    pub const TYPES: &[&str] = &[
        "minecraft:constant",
        "minecraft:uniform",
        "minecraft:clamped_normal",
        "minecraft:trapezoid",
    ];

    pub fn validate(min_value: f32, max_value: f32, value: FloatProvider) -> io::Result<()> {
        if value.min() < min_value {
            return Err(invalid(format!(
                "Value provider too low: {min_value} [{}-{}]",
                value.min(),
                value.max()
            )));
        }
        if value.max() > max_value {
            return Err(invalid(format!(
                "Value provider too high: {max_value} [{}-{}]",
                value.min(),
                value.max()
            )));
        }
        Ok(())
    }

    pub fn validate_min(min_value: f32, value: FloatProvider) -> io::Result<()> {
        if value.min() < min_value {
            return Err(invalid(format!(
                "Value provider too low: {min_value} [{}-{}]",
                value.min(),
                value.max()
            )));
        }
        Ok(())
    }

    pub fn from_json(value: &Value) -> io::Result<FloatProvider> {
        if let Some(raw) = value.as_f64() {
            let constant = raw as f32;
            if !constant.is_finite() {
                return Err(invalid("Non-finite constant float provider"));
            }
            return Ok(FloatProvider::Constant(ConstantFloat::of(constant)));
        }
        let object = read_object(value)?;
        match read_type(object)? {
            "constant" => Ok(FloatProvider::Constant(ConstantFloat::from_json(object)?)),
            "uniform" => Ok(FloatProvider::Uniform(UniformFloat::from_json(object)?)),
            "clamped_normal" => Ok(FloatProvider::ClampedNormal(ClampedNormalFloat::from_json(
                object,
            )?)),
            "trapezoid" => Ok(FloatProvider::Trapezoid(TrapezoidFloat::from_json(object)?)),
            other => Err(invalid(format!("Unknown float provider type '{other}'"))),
        }
    }

    pub fn from_json_in_range(
        value: &Value,
        min_value: f32,
        max_value: f32,
    ) -> io::Result<FloatProvider> {
        let provider = Self::from_json(value)?;
        Self::validate(min_value, max_value, provider)?;
        Ok(provider)
    }

    pub fn from_json_min(value: &Value, min_value: f32) -> io::Result<FloatProvider> {
        let provider = Self::from_json(value)?;
        Self::validate_min(min_value, provider)?;
        Ok(provider)
    }

    pub fn to_json(provider: FloatProvider) -> Value {
        match provider {
            FloatProvider::Constant(p) => json!(p.value()),
            FloatProvider::Uniform(p) => p.to_json(),
            FloatProvider::ClampedNormal(p) => p.to_json(),
            FloatProvider::Trapezoid(p) => p.to_json(),
        }
    }
}

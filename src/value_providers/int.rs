//! Integer value providers matching `net.minecraft.util.valueproviders`.

use super::{clamp_f32, invalid, normal, read_f32, read_i32, read_object, read_type};
use crate::random::RandomSource;
use serde_json::{Map, Value, json};
use std::fmt;
use std::io;

#[derive(Clone, Debug, PartialEq)]
pub struct Weighted<T> {
    pub value: T,
    pub weight: i32,
}

impl<T> Weighted<T> {
    pub fn new(value: T, weight: i32) -> io::Result<Self> {
        if weight < 0 {
            return Err(invalid(format!("Weight should be >= 0: {weight}")));
        }
        Ok(Self { value, weight })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeightedList<T> {
    entries: Vec<Weighted<T>>,
    total_weight: i32,
}

impl<T> WeightedList<T> {
    pub fn new(entries: Vec<Weighted<T>>) -> io::Result<Self> {
        if entries.is_empty() {
            return Err(invalid("Weighted list must not be empty"));
        }
        let mut total_weight: i32 = 0;
        for entry in &entries {
            if entry.weight < 0 {
                return Err(invalid(format!("Weight should be >= 0: {}", entry.weight)));
            }
            total_weight = total_weight
                .checked_add(entry.weight)
                .ok_or_else(|| invalid("Weighted list total weight overflow"))?;
        }
        if total_weight <= 0 {
            return Err(invalid("Weighted list total weight must be positive"));
        }
        Ok(Self {
            entries,
            total_weight,
        })
    }

    pub fn unwrap(&self) -> &[Weighted<T>] {
        &self.entries
    }

    pub fn total_weight(&self) -> i32 {
        self.total_weight
    }

    pub fn get_random(&self, random: &mut impl RandomSource) -> Option<&T> {
        if self.total_weight <= 0 {
            return None;
        }
        let mut ticket = random.next_bounded(self.total_weight);
        for entry in &self.entries {
            ticket -= entry.weight;
            if ticket < 0 {
                return Some(&entry.value);
            }
        }
        None
    }

    pub fn get_random_or_throw(&self, random: &mut impl RandomSource) -> &T {
        self.get_random(random)
            .expect("non-empty weighted list with positive total weight")
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ConstantInt {
    value: i32,
}

impl ConstantInt {
    pub const ZERO: Self = Self { value: 0 };

    pub const fn of(value: i32) -> Self {
        if value == 0 {
            Self::ZERO
        } else {
            Self { value }
        }
    }

    pub const fn value(self) -> i32 {
        self.value
    }

    pub fn sample(self, _random: &mut impl RandomSource) -> i32 {
        self.value
    }

    pub const fn min_inclusive(self) -> i32 {
        self.value
    }

    pub const fn max_inclusive(self) -> i32 {
        self.value
    }

    pub fn from_json(object: &Map<String, Value>) -> io::Result<Self> {
        Ok(Self::of(read_i32(object, "value")?))
    }

    pub fn to_json(self) -> Value {
        json!({ "type": "minecraft:constant", "value": self.value })
    }
}

impl fmt::Display for ConstantInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.value)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct UniformInt {
    min_inclusive: i32,
    max_inclusive: i32,
}

impl UniformInt {
    pub fn of(min_inclusive: i32, max_inclusive: i32) -> io::Result<Self> {
        if max_inclusive < min_inclusive {
            return Err(invalid(format!(
                "Max must be at least min, min_inclusive: {min_inclusive}, max_inclusive: {max_inclusive}"
            )));
        }
        Ok(Self {
            min_inclusive,
            max_inclusive,
        })
    }

    pub const fn min_inclusive(self) -> i32 {
        self.min_inclusive
    }

    pub const fn max_inclusive(self) -> i32 {
        self.max_inclusive
    }

    pub fn sample(self, random: &mut impl RandomSource) -> i32 {
        random.next_int_inclusive(self.min_inclusive, self.max_inclusive)
    }

    pub fn from_json(object: &Map<String, Value>) -> io::Result<Self> {
        Self::of(
            read_i32(object, "min_inclusive")?,
            read_i32(object, "max_inclusive")?,
        )
    }

    pub fn to_json(self) -> Value {
        json!({
            "type": "minecraft:uniform",
            "min_inclusive": self.min_inclusive,
            "max_inclusive": self.max_inclusive,
        })
    }
}

impl fmt::Display for UniformInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}-{}]", self.min_inclusive, self.max_inclusive)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BiasedToBottomInt {
    min_inclusive: i32,
    max_inclusive: i32,
}

impl BiasedToBottomInt {
    pub fn of(min_inclusive: i32, max_inclusive: i32) -> io::Result<Self> {
        if max_inclusive < min_inclusive {
            return Err(invalid(format!(
                "Max must be at least min, min_inclusive: {min_inclusive}, max_inclusive: {max_inclusive}"
            )));
        }
        Ok(Self {
            min_inclusive,
            max_inclusive,
        })
    }

    pub const fn min_inclusive(self) -> i32 {
        self.min_inclusive
    }

    pub const fn max_inclusive(self) -> i32 {
        self.max_inclusive
    }

    pub fn sample(self, random: &mut impl RandomSource) -> i32 {
        let span = self
            .max_inclusive
            .wrapping_sub(self.min_inclusive)
            .wrapping_add(1);
        let first = random.next_bounded(span);
        self.min_inclusive
            .wrapping_add(random.next_bounded(first.wrapping_add(1)))
    }

    pub fn from_json(object: &Map<String, Value>) -> io::Result<Self> {
        Self::of(
            read_i32(object, "min_inclusive")?,
            read_i32(object, "max_inclusive")?,
        )
    }

    pub fn to_json(self) -> Value {
        json!({
            "type": "minecraft:biased_to_bottom",
            "min_inclusive": self.min_inclusive,
            "max_inclusive": self.max_inclusive,
        })
    }
}

impl fmt::Display for BiasedToBottomInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}-{}]", self.min_inclusive, self.max_inclusive)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VeryBiasedToBottomInt {
    min_inclusive: i32,
    max_inclusive: i32,
}

impl VeryBiasedToBottomInt {
    pub fn of(min_inclusive: i32, max_inclusive: i32) -> io::Result<Self> {
        if max_inclusive < min_inclusive {
            return Err(invalid(format!(
                "Max must be at least min, min_inclusive: {min_inclusive}, max_inclusive: {max_inclusive}"
            )));
        }
        Ok(Self {
            min_inclusive,
            max_inclusive,
        })
    }

    pub const fn min_inclusive(self) -> i32 {
        self.min_inclusive
    }

    pub const fn max_inclusive(self) -> i32 {
        self.max_inclusive
    }

    pub fn sample(self, random: &mut impl RandomSource) -> i32 {
        let span = self
            .max_inclusive
            .wrapping_sub(self.min_inclusive)
            .wrapping_add(1);
        let first = random.next_bounded(span);
        let second = random.next_bounded(first.wrapping_add(1));
        self.min_inclusive
            .wrapping_add(random.next_bounded(second.wrapping_add(1)))
    }

    pub fn from_json(object: &Map<String, Value>) -> io::Result<Self> {
        Self::of(
            read_i32(object, "min_inclusive")?,
            read_i32(object, "max_inclusive")?,
        )
    }

    pub fn to_json(self) -> Value {
        json!({
            "type": "minecraft:very_biased_to_bottom",
            "min_inclusive": self.min_inclusive,
            "max_inclusive": self.max_inclusive,
        })
    }
}

impl fmt::Display for VeryBiasedToBottomInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "[{}-{}]", self.min_inclusive, self.max_inclusive)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ClampedInt {
    source: Box<IntProvider>,
    min_inclusive: i32,
    max_inclusive: i32,
}

impl ClampedInt {
    pub fn of(source: IntProvider, min_inclusive: i32, max_inclusive: i32) -> io::Result<Self> {
        if max_inclusive < min_inclusive {
            return Err(invalid(format!(
                "Max must be at least min, min_inclusive: {min_inclusive}, max_inclusive: {max_inclusive}"
            )));
        }
        Ok(Self {
            source: Box::new(source),
            min_inclusive,
            max_inclusive,
        })
    }

    pub fn source(&self) -> &IntProvider {
        &self.source
    }

    pub fn sample(&self, random: &mut impl RandomSource) -> i32 {
        self.source
            .sample(random)
            .clamp(self.min_inclusive, self.max_inclusive)
    }

    pub fn min_inclusive(&self) -> i32 {
        self.min_inclusive.max(self.source.min_inclusive())
    }

    pub fn max_inclusive(&self) -> i32 {
        self.max_inclusive.min(self.source.max_inclusive())
    }

    pub fn from_json(object: &Map<String, Value>) -> io::Result<Self> {
        let source_value = object
            .get("source")
            .ok_or_else(|| invalid("Missing 'source' in clamped int provider"))?;
        let source = IntProviders::from_json(source_value)?;
        Self::of(
            source,
            read_i32(object, "min_inclusive")?,
            read_i32(object, "max_inclusive")?,
        )
    }

    pub fn to_json(&self) -> Value {
        json!({
            "type": "minecraft:clamped",
            "source": IntProviders::to_json(&self.source),
            "min_inclusive": self.min_inclusive,
            "max_inclusive": self.max_inclusive,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ClampedNormalInt {
    mean: f32,
    deviation: f32,
    min_inclusive: i32,
    max_inclusive: i32,
}

impl ClampedNormalInt {
    pub fn of(
        mean: f32,
        deviation: f32,
        min_inclusive: i32,
        max_inclusive: i32,
    ) -> io::Result<Self> {
        if max_inclusive < min_inclusive {
            return Err(invalid(format!(
                "Max must be larger than min: [{min_inclusive}, {max_inclusive}]"
            )));
        }
        Ok(Self {
            mean,
            deviation,
            min_inclusive,
            max_inclusive,
        })
    }

    pub const fn mean(self) -> f32 {
        self.mean
    }

    pub const fn deviation(self) -> f32 {
        self.deviation
    }

    pub const fn min_inclusive(self) -> i32 {
        self.min_inclusive
    }

    pub const fn max_inclusive(self) -> i32 {
        self.max_inclusive
    }

    pub fn sample(self, random: &mut impl RandomSource) -> i32 {
        Self::sample_with(
            random,
            self.mean,
            self.deviation,
            self.min_inclusive as f32,
            self.max_inclusive as f32,
        )
    }

    pub fn sample_with(
        random: &mut impl RandomSource,
        mean: f32,
        deviation: f32,
        min_inclusive: f32,
        max_inclusive: f32,
    ) -> i32 {
        clamp_f32(
            normal(random, mean, deviation),
            min_inclusive,
            max_inclusive,
        ) as i32
    }

    pub fn from_json(object: &Map<String, Value>) -> io::Result<Self> {
        Self::of(
            read_f32(object, "mean")?,
            read_f32(object, "deviation")?,
            read_i32(object, "min_inclusive")?,
            read_i32(object, "max_inclusive")?,
        )
    }

    pub fn to_json(self) -> Value {
        json!({
            "type": "minecraft:clamped_normal",
            "mean": self.mean,
            "deviation": self.deviation,
            "min_inclusive": self.min_inclusive,
            "max_inclusive": self.max_inclusive,
        })
    }
}

impl fmt::Display for ClampedNormalInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "normal({}, {}) in [{}-{}]",
            self.mean, self.deviation, self.min_inclusive, self.max_inclusive
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrapezoidInt {
    min_inclusive: i32,
    max_inclusive: i32,
    plateau: i32,
}

impl TrapezoidInt {
    pub fn of(min_inclusive: i32, max_inclusive: i32, plateau: i32) -> io::Result<Self> {
        if max_inclusive < min_inclusive {
            return Err(invalid(format!(
                "Max must be larger than min: [{min_inclusive}, {max_inclusive}]"
            )));
        }
        if plateau > max_inclusive.wrapping_sub(min_inclusive) {
            return Err(invalid(format!(
                "Plateau can at most be the full span: [{min_inclusive}, {max_inclusive}]"
            )));
        }
        Ok(Self {
            min_inclusive,
            max_inclusive,
            plateau,
        })
    }

    pub fn triangle(range: i32) -> io::Result<IntProvider> {
        Ok(IntProvider::Trapezoid(Self::of(-range, range, 0)?))
    }

    pub const fn min_inclusive(self) -> i32 {
        self.min_inclusive
    }

    pub const fn max_inclusive(self) -> i32 {
        self.max_inclusive
    }

    pub const fn plateau(self) -> i32 {
        self.plateau
    }

    pub fn sample(self, random: &mut impl RandomSource) -> i32 {
        if self.plateau == 0 && self.max_inclusive == -self.min_inclusive {
            let bound = self.max_inclusive.wrapping_add(1);
            return random
                .next_bounded(bound)
                .wrapping_sub(random.next_bounded(bound));
        }
        let range = self.max_inclusive.wrapping_sub(self.min_inclusive);
        if self.plateau == range {
            return random.next_int_inclusive(self.min_inclusive, self.max_inclusive);
        }
        let plateau_start = (range - self.plateau) / 2;
        let plateau_end = range - plateau_start;
        self.min_inclusive
            .wrapping_add(random.next_int_inclusive(0, plateau_end))
            .wrapping_add(random.next_int_inclusive(0, plateau_start))
    }

    pub fn from_json(object: &Map<String, Value>) -> io::Result<Self> {
        Self::of(
            read_i32(object, "min")?,
            read_i32(object, "max")?,
            read_i32(object, "plateau")?,
        )
    }

    pub fn to_json(self) -> Value {
        json!({
            "type": "minecraft:trapezoid",
            "min": self.min_inclusive,
            "max": self.max_inclusive,
            "plateau": self.plateau,
        })
    }
}

impl fmt::Display for TrapezoidInt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "trapezoid({}) in [{}-{}]",
            self.plateau, self.min_inclusive, self.max_inclusive
        )
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct WeightedListInt {
    distribution: WeightedList<IntProvider>,
    min_value: i32,
    max_value: i32,
}

impl WeightedListInt {
    pub fn new(distribution: WeightedList<IntProvider>) -> Self {
        let mut min_value = i32::MAX;
        let mut max_value = i32::MIN;
        for entry in distribution.unwrap() {
            min_value = min_value.min(entry.value.min_inclusive());
            max_value = max_value.max(entry.value.max_inclusive());
        }
        Self {
            distribution,
            min_value,
            max_value,
        }
    }

    pub fn distribution(&self) -> &WeightedList<IntProvider> {
        &self.distribution
    }

    pub fn sample(&self, random: &mut impl RandomSource) -> i32 {
        self.distribution.get_random_or_throw(random).sample(random)
    }

    pub const fn min_inclusive(&self) -> i32 {
        self.min_value
    }

    pub const fn max_inclusive(&self) -> i32 {
        self.max_value
    }

    pub fn from_json(object: &Map<String, Value>) -> io::Result<Self> {
        let list = object
            .get("distribution")
            .and_then(Value::as_array)
            .ok_or_else(|| invalid("Missing 'distribution' array in weighted_list int provider"))?;
        let mut entries = Vec::with_capacity(list.len());
        for item in list {
            let entry_obj = read_object(item)?;
            let data = entry_obj
                .get("data")
                .ok_or_else(|| invalid("Missing 'data' in weighted_list entry"))?;
            let weight = read_i32(entry_obj, "weight")?;
            entries.push(Weighted::new(IntProviders::from_json(data)?, weight)?);
        }
        Ok(Self::new(WeightedList::new(entries)?))
    }

    pub fn to_json(&self) -> Value {
        let distribution: Vec<Value> = self
            .distribution
            .unwrap()
            .iter()
            .map(|entry| {
                json!({
                    "data": IntProviders::to_json(&entry.value),
                    "weight": entry.weight,
                })
            })
            .collect();
        json!({
            "type": "minecraft:weighted_list",
            "distribution": distribution,
        })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum IntProvider {
    Constant(ConstantInt),
    Uniform(UniformInt),
    BiasedToBottom(BiasedToBottomInt),
    VeryBiasedToBottom(VeryBiasedToBottomInt),
    Clamped(ClampedInt),
    WeightedList(Box<WeightedListInt>),
    ClampedNormal(ClampedNormalInt),
    Trapezoid(TrapezoidInt),
}

impl IntProvider {
    pub fn sample(&self, random: &mut impl RandomSource) -> i32 {
        match self {
            Self::Constant(p) => p.sample(random),
            Self::Uniform(p) => p.sample(random),
            Self::BiasedToBottom(p) => p.sample(random),
            Self::VeryBiasedToBottom(p) => p.sample(random),
            Self::Clamped(p) => p.sample(random),
            Self::WeightedList(p) => p.sample(random),
            Self::ClampedNormal(p) => p.sample(random),
            Self::Trapezoid(p) => p.sample(random),
        }
    }

    pub fn min_inclusive(&self) -> i32 {
        match self {
            Self::Constant(p) => p.min_inclusive(),
            Self::Uniform(p) => p.min_inclusive(),
            Self::BiasedToBottom(p) => p.min_inclusive(),
            Self::VeryBiasedToBottom(p) => p.min_inclusive(),
            Self::Clamped(p) => p.min_inclusive(),
            Self::WeightedList(p) => p.min_inclusive(),
            Self::ClampedNormal(p) => p.min_inclusive(),
            Self::Trapezoid(p) => p.min_inclusive(),
        }
    }

    pub fn max_inclusive(&self) -> i32 {
        match self {
            Self::Constant(p) => p.max_inclusive(),
            Self::Uniform(p) => p.max_inclusive(),
            Self::BiasedToBottom(p) => p.max_inclusive(),
            Self::VeryBiasedToBottom(p) => p.max_inclusive(),
            Self::Clamped(p) => p.max_inclusive(),
            Self::WeightedList(p) => p.max_inclusive(),
            Self::ClampedNormal(p) => p.max_inclusive(),
            Self::Trapezoid(p) => p.max_inclusive(),
        }
    }

    pub const fn type_id(&self) -> &'static str {
        match self {
            Self::Constant(_) => "minecraft:constant",
            Self::Uniform(_) => "minecraft:uniform",
            Self::BiasedToBottom(_) => "minecraft:biased_to_bottom",
            Self::VeryBiasedToBottom(_) => "minecraft:very_biased_to_bottom",
            Self::Clamped(_) => "minecraft:clamped",
            Self::WeightedList(_) => "minecraft:weighted_list",
            Self::ClampedNormal(_) => "minecraft:clamped_normal",
            Self::Trapezoid(_) => "minecraft:trapezoid",
        }
    }
}

pub struct IntProviders;

impl IntProviders {
    pub const TYPES: &[&str] = &[
        "minecraft:constant",
        "minecraft:uniform",
        "minecraft:biased_to_bottom",
        "minecraft:very_biased_to_bottom",
        "minecraft:clamped",
        "minecraft:weighted_list",
        "minecraft:clamped_normal",
        "minecraft:trapezoid",
    ];

    pub fn validate(min_value: i32, max_value: i32, value: &IntProvider) -> io::Result<()> {
        if value.min_inclusive() < min_value {
            return Err(invalid(format!(
                "Value provider too low: {min_value} [{}-{}]",
                value.min_inclusive(),
                value.max_inclusive()
            )));
        }
        if value.max_inclusive() > max_value {
            return Err(invalid(format!(
                "Value provider too high: {max_value} [{}-{}]",
                value.min_inclusive(),
                value.max_inclusive()
            )));
        }
        Ok(())
    }

    pub fn from_json(value: &Value) -> io::Result<IntProvider> {
        if let Some(raw) = value.as_i64() {
            let constant = i32::try_from(raw)
                .map_err(|_| invalid("Constant int provider out of i32 range"))?;
            return Ok(IntProvider::Constant(ConstantInt::of(constant)));
        }
        let object = read_object(value)?;
        match read_type(object)? {
            "constant" => Ok(IntProvider::Constant(ConstantInt::from_json(object)?)),
            "uniform" => Ok(IntProvider::Uniform(UniformInt::from_json(object)?)),
            "biased_to_bottom" => Ok(IntProvider::BiasedToBottom(BiasedToBottomInt::from_json(
                object,
            )?)),
            "very_biased_to_bottom" => Ok(IntProvider::VeryBiasedToBottom(
                VeryBiasedToBottomInt::from_json(object)?,
            )),
            "clamped" => Ok(IntProvider::Clamped(ClampedInt::from_json(object)?)),
            "weighted_list" => Ok(IntProvider::WeightedList(Box::new(
                WeightedListInt::from_json(object)?,
            ))),
            "clamped_normal" => Ok(IntProvider::ClampedNormal(ClampedNormalInt::from_json(
                object,
            )?)),
            "trapezoid" => Ok(IntProvider::Trapezoid(TrapezoidInt::from_json(object)?)),
            other => Err(invalid(format!("Unknown int provider type '{other}'"))),
        }
    }

    pub fn from_json_in_range(
        value: &Value,
        min_value: i32,
        max_value: i32,
    ) -> io::Result<IntProvider> {
        let provider = Self::from_json(value)?;
        Self::validate(min_value, max_value, &provider)?;
        Ok(provider)
    }

    pub fn from_json_non_negative(value: &Value) -> io::Result<IntProvider> {
        Self::from_json_in_range(value, 0, i32::MAX)
    }

    pub fn from_json_positive(value: &Value) -> io::Result<IntProvider> {
        Self::from_json_in_range(value, 1, i32::MAX)
    }

    pub fn to_json(provider: &IntProvider) -> Value {
        match provider {
            IntProvider::Constant(p) => json!(p.value()),
            IntProvider::Uniform(p) => p.to_json(),
            IntProvider::BiasedToBottom(p) => p.to_json(),
            IntProvider::VeryBiasedToBottom(p) => p.to_json(),
            IntProvider::Clamped(p) => p.to_json(),
            IntProvider::WeightedList(p) => p.to_json(),
            IntProvider::ClampedNormal(p) => p.to_json(),
            IntProvider::Trapezoid(p) => p.to_json(),
        }
    }
}

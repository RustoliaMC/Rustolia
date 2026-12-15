//! Deterministic integer and float value providers matching Canvas `0cb80d2c`
//! (`net.minecraft.util.valueproviders`).

pub mod float;
pub mod int;

pub use float::{
    ClampedNormalFloat, ConstantFloat, FloatProvider, FloatProviders, MultipliedFloats,
    SampledFloat, TrapezoidFloat, UniformFloat,
};
pub use int::{
    BiasedToBottomInt, ClampedInt, ClampedNormalInt, ConstantInt, IntProvider, IntProviders,
    TrapezoidInt, UniformInt, VeryBiasedToBottomInt, Weighted, WeightedList, WeightedListInt,
};

use crate::random::RandomSource;
use serde_json::{Map, Value};
use std::io;

pub(crate) fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

pub(crate) fn strip_minecraft_prefix(id: &str) -> &str {
    id.strip_prefix("minecraft:").unwrap_or(id)
}

pub(crate) fn read_object(value: &Value) -> io::Result<&Map<String, Value>> {
    value
        .as_object()
        .ok_or_else(|| invalid("Expected value provider object"))
}

pub(crate) fn read_type(object: &Map<String, Value>) -> io::Result<&str> {
    object
        .get("type")
        .and_then(Value::as_str)
        .map(strip_minecraft_prefix)
        .ok_or_else(|| invalid("Missing value provider type"))
}

pub(crate) fn read_i32(object: &Map<String, Value>, field: &str) -> io::Result<i32> {
    let raw = object
        .get(field)
        .and_then(Value::as_i64)
        .ok_or_else(|| invalid(format!("Missing integer field '{field}'")))?;
    i32::try_from(raw).map_err(|_| invalid(format!("Integer field '{field}' out of i32 range")))
}

pub(crate) fn read_f32(object: &Map<String, Value>, field: &str) -> io::Result<f32> {
    let raw = object
        .get(field)
        .and_then(Value::as_f64)
        .ok_or_else(|| invalid(format!("Missing float field '{field}'")))?;
    let value = raw as f32;
    if !value.is_finite() {
        return Err(invalid(format!("Non-finite float field '{field}'")));
    }
    Ok(value)
}

pub(crate) fn normal(random: &mut impl RandomSource, mean: f32, deviation: f32) -> f32 {
    mean + (random.next_gaussian() as f32) * deviation
}

pub(crate) fn clamp_f32(value: f32, min: f32, max: f32) -> f32 {
    if value < min {
        min
    } else if value > max {
        max
    } else {
        value
    }
}

//! Inclusive numeric bounds used by advancement predicates.

use super::{invalid, optional};
use crate::components::predicates::Bounds;
use serde_json::Value;
use std::io;

pub use crate::components::predicates::Bounds as MinMaxBounds;

pub type Ints = Bounds<i32>;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Doubles(pub Bounds<f64>);

impl Doubles {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        validate_range(Bounds::from_json(value)?, f64::total_cmp).map(Self)
    }

    pub fn matches(&self, value: f64) -> bool {
        self.0.matches(value)
    }

    pub fn matches_squared(&self, squared: f64) -> bool {
        Bounds {
            min: self.0.min.map(|n| n * n),
            max: self.0.max.map(|n| n * n),
        }
        .matches(squared)
    }
}

/// Rotation bounds retain endpoint order, including ranges crossing ±180°.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct FloatDegrees(pub Bounds<f32>);

impl FloatDegrees {
    pub fn from_json(value: &Value) -> io::Result<Self> {
        let number = |value: &Value| {
            value
                .as_number()
                .ok_or_else(|| invalid("expected a number"))?
                .to_string()
                .parse::<f32>()
                .map_err(invalid)
        };
        if let Some(fields) = value.as_object() {
            Ok(Self(Bounds {
                min: optional(fields, "min", number)?,
                max: optional(fields, "max", number)?,
            }))
        } else {
            let point = Some(number(value)?);
            Ok(Self(Bounds {
                min: point,
                max: point,
            }))
        }
    }
}

/// Parse a complete Brigadier range argument.
pub fn ints_from_range(argument: &str) -> io::Result<Ints> {
    let bounds = range_argument(argument)?;
    validate_range(bounds, i32::cmp)
}

/// Parse a complete Brigadier range argument.
pub fn doubles_from_range(argument: &str) -> io::Result<Doubles> {
    let bounds = range_argument(argument)?;
    validate_range(bounds, f64::total_cmp).map(Doubles)
}

impl FloatDegrees {
    pub fn from_range(argument: &str) -> io::Result<Self> {
        range_argument(argument).map(Self)
    }
}

fn validate_range<T>(
    bounds: Bounds<T>,
    cmp: impl FnOnce(&T, &T) -> std::cmp::Ordering,
) -> io::Result<Bounds<T>> {
    if matches!((&bounds.min, &bounds.max), (Some(min), Some(max)) if cmp(min, max).is_gt()) {
        return Err(invalid("argument.range.swapped"));
    }
    Ok(bounds)
}

fn range_argument<T: Copy + std::str::FromStr>(argument: &str) -> io::Result<Bounds<T>> {
    let number = |part: &str| {
        if part.is_empty() {
            return Ok(None);
        }
        if !part
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-'))
        {
            return Err(invalid("invalid range number"));
        }
        part.parse::<T>()
            .map(Some)
            .map_err(|_| invalid("invalid range number"))
    };
    let (min, max) = if let Some((min, max)) = argument.split_once("..") {
        if max.starts_with('.') && max.as_bytes().get(1) == Some(&b'.') {
            return Err(invalid("invalid range number"));
        }
        (number(min)?, number(max)?)
    } else {
        let point = number(argument)?;
        (point, point)
    };
    if min.is_none() && max.is_none() {
        return Err(invalid("argument.range.empty"));
    }
    Ok(Bounds { min, max })
}

/// The cached squared bounds in Canvas apply to each endpoint independently.
pub fn matches_squared_ints(bounds: Ints, squared: i64) -> bool {
    Bounds {
        min: bounds.min.map(|n| i64::from(n).pow(2)),
        max: bounds.max.map(|n| i64::from(n).pow(2)),
    }
    .matches(squared)
}

pub(super) trait DecodeBounds: Default {
    fn decode(value: &Value) -> io::Result<Self>;
}

impl DecodeBounds for Ints {
    fn decode(value: &Value) -> io::Result<Self> {
        Self::from_json(value)
    }
}

impl DecodeBounds for Doubles {
    fn decode(value: &Value) -> io::Result<Self> {
        Self::from_json(value)
    }
}

pub(super) fn bound<B: DecodeBounds>(fields: &super::Fields, name: &str) -> io::Result<B> {
    Ok(optional(fields, name, B::decode)?.unwrap_or_default())
}

use crate::components::{ComponentValueCodec, predicates::HolderSet};
use crate::phys::{BlockPos, Direction};
use crate::value_providers::{IntProvider, IntProviders};
use serde_json::{Map, Value, json};
use std::io;

pub(super) type Fields = Map<String, Value>;

pub(super) fn invalid(message: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

pub(super) fn object(value: &Value) -> io::Result<&Fields> {
    value
        .as_object()
        .ok_or_else(|| invalid("expected an object"))
}

pub(super) fn list(value: &Value) -> io::Result<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| invalid("expected a list"))
}

pub(super) fn field<'a>(fields: &'a Fields, key: &str) -> io::Result<&'a Value> {
    fields
        .get(key)
        .ok_or_else(|| invalid(format!("missing {key}")))
}

pub(super) fn optional<T>(
    fields: &Fields,
    key: &str,
    default: T,
    decode: impl FnOnce(&Value) -> io::Result<T>,
) -> io::Result<T> {
    match fields.get(key).filter(|v| !v.is_null()) {
        Some(value) => decode(value),
        None => Ok(default),
    }
}

pub(super) fn integer(value: &Value) -> io::Result<i32> {
    let Value::Number(number) = value else {
        return Err(invalid("expected a number"));
    };
    if let Some(n) = number.as_i64() {
        return Ok(n as i32);
    }

    // JsonOps narrows Gson's parsed decimal with Number.intValue().
    let text = number.to_string();
    let unsigned = text.trim_start_matches('-');
    let (mantissa, exponent) = match unsigned.split_once(['e', 'E']) {
        Some((mantissa, exponent)) => (mantissa, exponent.parse::<i32>().map_err(invalid)?),
        None => (unsigned, 0),
    };
    let whole_digits = mantissa.split('.').next().unwrap_or_default().len();
    let integer_digits = (whole_digits as i64 + i64::from(exponent)).max(0) as usize;
    let mut digits = mantissa.bytes().filter(u8::is_ascii_digit);
    let mut truncated = 0_i32;
    for _ in 0..integer_digits {
        let Some(digit) = digits.next() else {
            let shift = integer_digits - mantissa.bytes().filter(u8::is_ascii_digit).count();
            truncated = truncated.wrapping_mul(10_i32.wrapping_pow(shift as u32));
            break;
        };
        truncated = truncated
            .wrapping_mul(10)
            .wrapping_add(i32::from(digit - b'0'));
    }
    Ok(if text.starts_with('-') {
        truncated.wrapping_neg()
    } else {
        truncated
    })
}

pub(super) fn int_in(value: &Value, min: i32, max: i32) -> io::Result<i32> {
    let n = integer(value)?;
    if (min..=max).contains(&n) {
        Ok(n)
    } else {
        Err(invalid(format!("{n} is outside [{min}, {max}]")))
    }
}

pub(super) fn number(value: &Value) -> io::Result<f64> {
    numeric_text(value)?.parse().map_err(invalid)
}

pub(super) fn float(value: &Value) -> io::Result<f32> {
    numeric_text(value)?.parse().map_err(invalid)
}

fn numeric_text(value: &Value) -> io::Result<String> {
    match value {
        Value::Number(number) => Ok(number.to_string()),
        _ => Err(invalid("expected a number")),
    }
}

pub(super) fn boolean(value: &Value) -> io::Result<bool> {
    value.as_bool().ok_or_else(|| invalid("expected a boolean"))
}

pub(super) fn string(value: &Value) -> io::Result<&str> {
    value.as_str().ok_or_else(|| invalid("expected a string"))
}

pub(super) fn identifier(value: &Value) -> io::Result<String> {
    match HolderSet::from_json(value)? {
        HolderSet::Direct(mut ids) if value.is_string() => Ok(ids.remove(0)),
        _ => Err(invalid("expected a resource identifier")),
    }
}

pub(super) fn holder_set(
    value: &Value,
    registry: &str,
    codecs: &impl ComponentValueCodec,
) -> io::Result<HolderSet> {
    let set = HolderSet::from_json(value)?;
    match &set {
        HolderSet::Tag(id) => codecs.validate_holder(registry, id, true)?,
        HolderSet::Direct(ids) => {
            for id in ids {
                codecs.validate_holder(registry, id, false)?;
            }
        }
    }
    Ok(set)
}

pub(super) fn holder_set_json(set: &HolderSet) -> Value {
    match set {
        HolderSet::Tag(tag) => Value::String(format!("#{tag}")),
        HolderSet::Direct(ids) if ids.len() == 1 => Value::String(ids[0].clone()),
        HolderSet::Direct(ids) => Value::Array(ids.iter().cloned().map(Value::String).collect()),
    }
}

pub(super) fn dispatch(fields: &Fields) -> io::Result<String> {
    identifier(field(fields, "type")?)
}

pub(super) fn typed(id: &str, fields: impl IntoIterator<Item = (&'static str, Value)>) -> Value {
    let mut result = Fields::new();
    result.insert("type".into(), Value::String(id.into()));
    result.extend(fields.into_iter().map(|(key, value)| (key.into(), value)));
    Value::Object(result)
}

pub(super) fn position(value: &Value) -> io::Result<BlockPos> {
    let [x, y, z] = list(value)? else {
        return Err(invalid("expected three coordinates"));
    };
    Ok([integer(x)?, integer(y)?, integer(z)?])
}

pub(super) fn bounded_offset(value: &Value) -> io::Result<BlockPos> {
    let pos = position(value)?;
    if pos.into_iter().all(|n| (-16..=16).contains(&n)) {
        Ok(pos)
    } else {
        Err(invalid("offset exceeds 16 blocks per axis"))
    }
}

pub(super) fn add(pos: BlockPos, [dx, dy, dz]: BlockPos) -> BlockPos {
    [
        pos[0].wrapping_add(dx),
        pos[1].wrapping_add(dy),
        pos[2].wrapping_add(dz),
    ]
}

pub(super) fn direction(value: &Value) -> io::Result<Direction> {
    let name = string(value)?;
    Direction::ALL
        .into_iter()
        .find(|d| direction_name(*d) == name)
        .ok_or_else(|| invalid(format!("unknown direction {name}")))
}

pub(super) fn direction_name(value: Direction) -> &'static str {
    match value {
        Direction::Down => "down",
        Direction::Up => "up",
        Direction::North => "north",
        Direction::South => "south",
        Direction::West => "west",
        Direction::East => "east",
    }
}

/// Registry-dependent parts of placement JSON. Use `NbtValues` for structural
/// decoding, or `RegistrySnapshot` to resolve block states and holder IDs.
/// A feature registry can also supply the codec for an inline feature type.
pub trait PlacementValueCodec: ComponentValueCodec {
    fn normalize_block_state(
        &self,
        state: crate::registry::BlockState,
    ) -> io::Result<crate::registry::BlockState> {
        Ok(state)
    }

    fn decode_feature_fields(
        &self,
        _type_id: &str,
        fields: Map<String, Value>,
    ) -> io::Result<Map<String, Value>> {
        Ok(fields)
    }
}

impl PlacementValueCodec for crate::components::NbtValues {}

impl PlacementValueCodec for crate::registry::RegistrySnapshot {
    fn normalize_block_state(
        &self,
        mut state: crate::registry::BlockState,
    ) -> io::Result<crate::registry::BlockState> {
        let default = self
            .default_block_state(&state.name)
            .and_then(|id| self.block_state(id))
            .ok_or_else(|| invalid(format!("missing default state for {}", state.name)))?;
        if state.properties.is_empty() {
            return Ok(state);
        }

        // Each property codec defaults independently when its value is absent or invalid.
        let mut resolved = default.properties.clone();
        for (key, value) in &state.properties {
            if let Some(index) = resolved.iter().position(|(name, _)| name == key) {
                let previous = std::mem::replace(&mut resolved[index].1, value.clone());
                let pairs: Vec<_> = resolved
                    .iter()
                    .map(|(key, value)| (key.as_str(), value.as_str()))
                    .collect();
                if self.block_state_id(&state.name, &pairs).is_none() {
                    resolved[index].1 = previous;
                }
            }
        }
        state.properties = if resolved == default.properties {
            Vec::new()
        } else {
            resolved
        };
        Ok(state)
    }
}

/// Adapt JSON numeric narrowing to the shared IntProvider decoder.
pub(super) fn int_provider(value: &Value, min: i32, max: i32) -> io::Result<IntProvider> {
    let provider = IntProviders::from_json(&normalize_int_provider(value)?)?;
    IntProviders::validate(min, max, &provider)?;
    Ok(provider)
}

fn normalize_int_provider(value: &Value) -> io::Result<Value> {
    if value.is_number() {
        return Ok(json!(integer(value)?));
    }
    let fields = object(value)?;
    let id = dispatch(fields)?;
    let mut normalized = Fields::new();
    normalized.insert("type".into(), json!(id));

    let integer_fields: &[&str] = match id.as_str() {
        "minecraft:constant" => &["value"],
        "minecraft:trapezoid" => &["min", "max", "plateau"],
        "minecraft:weighted_list" => {
            let entries = list(field(fields, "distribution")?)?
                .iter()
                .map(|entry| {
                    let entry = object(entry)?;
                    Ok(json!({
                        "data": normalize_int_provider(field(entry, "data")?)?,
                        "weight": integer(field(entry, "weight")?)?,
                    }))
                })
                .collect::<io::Result<_>>()?;
            normalized.insert("distribution".into(), Value::Array(entries));
            &[]
        }
        "minecraft:clamped" => {
            normalized.insert(
                "source".into(),
                normalize_int_provider(field(fields, "source")?)?,
            );
            &["min_inclusive", "max_inclusive"]
        }
        "minecraft:clamped_normal" => {
            for key in ["mean", "deviation"] {
                normalized.insert(key.into(), json!(float(field(fields, key)?)?));
            }
            &["min_inclusive", "max_inclusive"]
        }
        "minecraft:uniform" | "minecraft:biased_to_bottom" | "minecraft:very_biased_to_bottom" => {
            &["min_inclusive", "max_inclusive"]
        }
        _ => return Err(invalid(format!("unknown int provider {id}"))),
    };
    for &key in integer_fields {
        normalized.insert(key.into(), json!(integer(field(fields, key)?)?));
    }
    Ok(Value::Object(normalized))
}

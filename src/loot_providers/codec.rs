use serde_json::{Map, Value};
use std::{fmt::Display, io};

use crate::command_args::resources::normalize_identifier;

pub(super) type Fields = Map<String, Value>;

pub(super) fn invalid(message: impl Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_string())
}

pub(super) fn fields(value: &Value) -> io::Result<&Fields> {
    value
        .as_object()
        .ok_or_else(|| invalid("expected provider object"))
}

pub(super) fn field<'a>(fields: &'a Fields, name: &str) -> io::Result<&'a Value> {
    optional(fields, name).ok_or_else(|| invalid(format!("missing {name}")))
}

pub(super) fn optional<'a>(fields: &'a Fields, name: &str) -> Option<&'a Value> {
    fields.get(name).filter(|value| !value.is_null())
}

pub(super) fn array(value: &Value) -> io::Result<&[Value]> {
    value
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| invalid("expected list"))
}

pub(super) fn string(value: &Value) -> io::Result<&str> {
    value.as_str().ok_or_else(|| invalid("expected string"))
}

pub(super) fn identifier(raw: &str) -> io::Result<String> {
    let id =
        normalize_identifier(raw).ok_or_else(|| invalid(format!("invalid identifier {raw}")))?;
    if id.starts_with("..:") {
        return Err(invalid(format!("invalid namespace in {raw}")));
    }
    Ok(id)
}

pub(super) fn id(value: &Value) -> io::Result<String> {
    identifier(string(value)?)
}

pub(super) fn float(value: &Value) -> io::Result<f32> {
    value
        .as_number()
        .ok_or_else(|| invalid("expected float"))?
        .to_string()
        .parse()
        .map_err(invalid)
}

/// Gson's lazy Number truncates decimal fractions and returns the low 32 bits.
pub(super) fn int(value: &Value) -> io::Result<i32> {
    let number = value
        .as_number()
        .ok_or_else(|| invalid("expected integer"))?;
    if let Some(value) = number.as_i64() {
        return Ok(value as i32);
    }
    let text = number.to_string();
    let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((&text, "0"));
    let exponent = i64::from(exponent.parse::<i32>().map_err(invalid)?);
    let digits = mantissa.strip_prefix('-').unwrap_or(mantissa);
    let integral = digits.find('.').unwrap_or(digits.len()) as i64 + exponent;
    if integral <= 0 {
        return Ok(0);
    }
    let mut count = 0;
    let mut value = 0i32;
    for digit in digits
        .bytes()
        .filter(u8::is_ascii_digit)
        .take(integral as usize)
    {
        value = value.wrapping_mul(10).wrapping_add(i32::from(digit - b'0'));
        count += 1;
    }
    let zeros = integral - count;
    if zeros >= 32 {
        return Ok(0);
    }
    value = value.wrapping_mul(10i32.wrapping_pow(zeros as u32));
    Ok(if mantissa.starts_with('-') {
        value.wrapping_neg()
    } else {
        value
    })
}

pub(super) fn float_json(value: f32) -> io::Result<Value> {
    if !value.is_finite() {
        return Err(invalid("nonfinite number cannot be written as JSON"));
    }
    serde_json::to_value(value).map_err(invalid)
}

pub(super) fn typed(kind: &str, fields: impl IntoIterator<Item = (String, Value)>) -> Value {
    let mut result = Fields::new();
    result.insert("type".into(), Value::String(kind.into()));
    result.extend(fields);
    Value::Object(result)
}

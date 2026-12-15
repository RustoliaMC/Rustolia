//! Identifier normalization and Canvas's pre-conversion hooks.

use std::borrow::Cow;

use super::{
    Conversion, Result,
    types::{MapType, Value},
};

pub fn identifier_parts(value: &str) -> Option<(&str, &str)> {
    let (namespace, path) = value.split_once(':').unwrap_or(("", value));
    let base = |c: u8| matches!(c, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'.' | b'-');
    if !namespace.bytes().all(base) || !path.bytes().all(|c| base(c) || c == b'/') {
        return None;
    }
    Some((
        if namespace.is_empty() {
            "minecraft"
        } else {
            namespace
        },
        path,
    ))
}

pub fn correct_namespace(value: &str) -> Cow<'_, str> {
    if let Some((namespace, path)) = identifier_parts(value)
        && (!value.contains(':') || value.starts_with(':'))
    {
        return Cow::Owned(format!("{namespace}:{path}"));
    }
    Cow::Borrowed(value)
}

pub fn correct_namespace_or_none(value: &str) -> Option<String> {
    match correct_namespace(value) {
        Cow::Borrowed(_) => None,
        Cow::Owned(value) => Some(value),
    }
}

pub fn enforce_for_path(map: &mut MapType, key: &str) {
    if let Some(replacement) = map
        .string(key)
        .as_deref()
        .and_then(correct_namespace_or_none)
    {
        map.insert(key, replacement.into());
    }
}

pub fn enforce_namespaced_id(
    key: impl Into<String>,
) -> impl Fn(&mut Value, &Conversion<'_>) -> Result<()> + Send + Sync {
    let key = key.into();
    move |value, ctx| {
        if let Some(map) = value.as_map_mut()
            && let Some(replacement) = map
                .get(&key)
                .and_then(|v| ctx.format.string(v))
                .as_deref()
                .and_then(correct_namespace_or_none)
        {
            map.insert(key.as_str(), replacement.into());
        }
        Ok(())
    }
}

pub fn enforce_namespaced_value(value: &mut Value, _: &Conversion<'_>) -> Result<()> {
    if let Some(replacement) = value
        .as_string()
        .as_deref()
        .and_then(correct_namespace_or_none)
    {
        *value = replacement.into();
    }
    Ok(())
}

pub fn unchanged(_: &mut Value, _: &Conversion<'_>) -> Result<()> {
    Ok(())
}

use std::borrow::Cow;

/// Normalizes a valid identifier using Canvas's default namespace.
/// Invalid identifiers are returned verbatim.
pub fn ensure_namespaced(input: &str) -> Cow<'_, str> {
    match identifier_parts(input, ':') {
        Some(("minecraft", path)) if !input.starts_with("minecraft:") => {
            Cow::Owned(format!("minecraft:{path}"))
        }
        _ => Cow::Borrowed(input),
    }
}

pub(super) fn identifier_parts(input: &str, separator: char) -> Option<(&str, &str)> {
    let (namespace, path) = match input.split_once(separator) {
        Some(("", path)) => ("minecraft", path),
        Some(parts) => parts,
        None => ("minecraft", input),
    };
    let valid = |byte: u8| {
        byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-' | b'.')
    };
    (namespace != ".."
        && namespace.bytes().all(valid)
        && path.bytes().all(|byte| byte == b'/' || valid(byte)))
    .then_some((namespace, path))
}

/// String codec used by namespaced schema templates.
#[derive(Clone, Copy, Debug)]
pub struct NamespacedStringCodec;

pub const NAMESPACED_STRING_CODEC: NamespacedStringCodec = NamespacedStringCodec;

impl NamespacedStringCodec {
    pub fn read(self, value: &str) -> Cow<'_, str> {
        ensure_namespaced(value)
    }

    pub fn write(self, value: &str) -> &str {
        value
    }
}

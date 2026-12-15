//! Standalone Canvas legacy data migrations through DataVersion 1963.
//! The reference Canvas revision is 0cb80d2c.
//!
//! Rustolia can include the adjacent integration module as a sibling to
//! install these rules in its shared registry or obtain a file-level fixer.
#![forbid(unsafe_code)]

mod chunk;
mod era;
mod flattening;
pub mod integration;
mod legacy;
mod names;
mod nbt;
pub(crate) mod registry;
pub(crate) mod schema;
pub(crate) mod stats;
mod text;
mod village;
pub(crate) mod walk;
pub(crate) mod walker_schema;

pub use nbt::{MapTag, NbtValue};
pub use registry::{DataTypeId, RegistrationKind, Version, VersionRegistration, VersionRegistry};

fn identifier_parts(name: &str) -> Option<(&str, &str)> {
    let (namespace, path) = name.split_once(':').unwrap_or(("minecraft", name));
    let namespace = if namespace.is_empty() {
        "minecraft"
    } else {
        namespace
    };
    (namespace
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-.".contains(&b))
        && path
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-./".contains(&b)))
    .then_some((namespace, path))
}

fn namespaced(name: &str) -> String {
    identifier_parts(name).map_or_else(|| name.to_owned(), |(ns, path)| format!("{ns}:{path}"))
}

#[cfg(test)]
mod tests;

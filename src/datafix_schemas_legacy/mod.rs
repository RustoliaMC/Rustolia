//! Canvas 26.3's legacy data-fix schemas from V99 through V2499.
//!
//! The registry preserves the schema keys in Canvas's data-fixer schedule,
//! including inheritance-only keys and the V1451 subversions. Templates
//! describe the registered data shapes, with references resolved against the
//! schema being queried. Item and objective hooks operate on caller-provided
//! values through [SchemaValue]. The Java package is null-marked. Rust uses
//! explicit [Option] results for missing registrations and fields.

#![forbid(unsafe_code)]

mod definitions;
mod hooks;
mod namespaced_schema;
mod schema;
mod template;

pub use hooks::{HookWarning, SchemaHook, SchemaValue, pack_namespaced_with_dot};
pub use namespaced_schema::{NAMESPACED_STRING_CODEC, NamespacedStringCodec, ensure_namespaced};
pub use schema::{
    ChoiceKeyPolicy, LEGACY_SCHEMAS, Schema, SchemaDefinition, SchemaVersion, schema_at,
};
pub use template::{ChoiceRegistry, TypeRegistration, TypeTemplate};

#[cfg(test)]
mod tests;

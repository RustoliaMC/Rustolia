#![forbid(unsafe_code)]
//! Standalone world and runtime primitives for Canvas 26.3 (revision 0cb80d2c).
//!
//! Registry-aware codecs, external clocks, world lookups, and server callbacks
//! use caller-provided adapters. This module uses the crate's existing JSON and
//! randomness dependencies.
//!
//! Java package defaults map to Rust's explicit Option types and module visibility.
//! The metadata-only packages (gametest, recipebook, sounds, damage sources,
//! effects, food, and score criteria) add no runtime behavior.

pub mod advancements;
pub mod containers;
pub mod crash;
pub mod flags;
pub mod locale;
pub mod references;
pub mod runtime;
pub mod scores;
pub mod stats;
pub mod ticks;
pub mod timeline;
pub mod version;
pub mod waypoints;
pub mod world;

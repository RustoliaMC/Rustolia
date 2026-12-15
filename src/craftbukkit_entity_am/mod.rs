//! Handle-addressed CraftBukkit views for Canvas 0cb80d2c and Paper 1f0289c0.
//!
//! Views carry identity alone. The host owns entity state, inventories, permissions,
//! and events. Validation and execution share one region-checked host transaction.
#![forbid(unsafe_code)]

mod contracts;
mod protocol;
mod registry;
mod snapshot;
mod views;

pub use protocol::*;
pub use registry::*;
pub use snapshot::*;
pub use views::*;

#[cfg(test)]
mod tests;

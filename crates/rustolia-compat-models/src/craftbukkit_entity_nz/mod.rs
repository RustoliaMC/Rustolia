//! Handle-backed CraftBukkit entity projections for Canvas 0cb80d2c / Paper 1f0289c0.
//!
//! The host owns live state and provides a transaction on the owning region. Views keep
//! only a handle, the expected class, and the ownership token captured when they bind.
#![forbid(unsafe_code)]

mod catalog;
mod contracts;
mod host;
mod memory;
mod methods;
mod player;
mod value;

pub use catalog::*;
pub use contracts::*;
pub use host::*;
pub use memory::*;
pub use methods::{Method, Parameter};
pub use player::{PlayerTeleportHost, PlayerTeleportRequest, TeleportCause};
pub use value::*;

#[cfg(test)]
mod tests;

//! Standalone item and inventory rules for Canvas 26.3 (protocol 777).
//! World effects are represented by requests or callbacks so that callers
//! retain control of entity creation, persistence and event dispatch.
#![forbid(unsafe_code)]

mod creative;
mod inventory;
mod item;
mod materials;
mod projectile;
mod registry;
mod slots;
mod use_on;

pub use creative::*;
pub use inventory::*;
pub use item::*;
pub use materials::*;
pub use projectile::*;
pub use registry::*;
pub use slots::*;
pub use use_on::*;

#[cfg(test)]
mod tests;

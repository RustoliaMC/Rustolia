//! Native JVM API bridge. World-facing projections resolve through the active
//! session on each call. Detached API values never carry a mutable world reference.

#![forbid(unsafe_code)]

pub(super) mod admission;
pub mod blocks;
pub mod commands;
pub(crate) mod containers;
pub(crate) mod effects;
pub mod entities;
pub mod events;
pub mod lifecycle;
pub(crate) mod menus;
pub(super) mod players;
pub mod scheduling;
pub mod services;
pub(crate) mod world;

#[cfg(test)]
mod tests;

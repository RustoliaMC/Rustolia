//! Standalone generators for the Canvas 26.3 (protocol 777) datapack registries.
//!
//! The built-in generators register codec values captured from the Java bootstraps at
//! Canvas revision `0cb80d2c`. They have no JVM or filesystem dependency at runtime.
//! Custom generators use the same registry, loot, and advancement builder APIs.
#![forbid(unsafe_code)]

pub mod advancements;
pub mod bootstrap;
mod catalog;
pub mod loot;
pub mod terrain;
pub mod worldgen;

pub use bootstrap::{
    BootstrapContext, BootstrapContextAccess, Error, Identifier, Registries, ResourceKey, Result,
};
pub use catalog::{Definition, Pack, Registry, UNMAPPED_SOURCES, definitions, source_definitions};

/// Generates the worldgen, loot and non-recipe advancement portions of the vanilla pack.
pub fn vanilla() -> Result<Registries> {
    let world = worldgen::vanilla()?;
    let mut context = BootstrapContext::new(&world);
    loot::vanilla(&mut context)?;
    advancements::vanilla(&mut context)?;
    let reloadable = context.finish()?;
    Ok(world.with_overlay(reloadable))
}

/// Generates the trade rebalance loot overrides. The result contains only the patch.
pub fn trade_rebalance(base: &Registries) -> Result<Registries> {
    let mut context = BootstrapContext::new(base);
    loot::trade_rebalance(&mut context)?;
    context.finish()
}

#[cfg(test)]
mod tests;

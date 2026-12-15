//! Standalone ports of the remaining `org.bukkit.*` Bukkit API subpackages from
//! Canvas `0cb80d2c` and Paper `1f0289c0` (MC 26.3).
//!
//! This crate-local subsystem completes the source coverage left open by the
//! larger `bukkit_api_*` modules. It owns twenty leaf packages that have no
//! server-side dependencies: `advancement`, `attribute`, `ban`, `boss`,
//! `damage`, `enchantments`, `help`, `loot`, `map`, `metadata`, `packs`,
//! `permissions`, `persistence`, `potion`, `profile`, `projectiles`,
//! `scheduler`, `spawner`, `structure` and `tag`.
//!
//! Java types that only declare abstract or service-bound methods (for example
//! [`boss::BossBar`], [`map::MapView`] or [`structure::StructureManager`]) are
//! represented as Rust traits so the contracts survive without a live server.
//! Types with self-contained logic (for example [`map::MapPalette`],
//! [`map::MinecraftFont`], [`attribute::AttributeModifier`],
//! [`persistence::PersistentDataContainer`] and
//! [`permissions::PermissibleBase`]) carry faithful Rust implementations.

#![forbid(unsafe_code)]

pub mod advancement;
pub mod attribute;
pub mod ban;
pub mod boss;
pub mod damage;
pub mod enchantments;
pub mod help;
pub mod loot;
pub mod map;
pub mod metadata;
pub mod packs;
pub mod permissions;
pub mod persistence;
pub mod potion;
pub mod profile;
pub mod projectiles;
pub mod scheduler;
pub mod spawner;
pub mod structure;
pub mod tag;

pub const CANVAS_REVISION: &str = "0cb80d2c";
pub const PAPER_REVISION: &str = "1f0289c0fb4ee09305f07053638e58b2a015975c";
pub const MINECRAFT_VERSION: &str = "26.3";

/// A single Java source that this subsystem claims to cover.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Source {
    /// Path relative to `paper-api/src/main/java/org/bukkit/`.
    pub path: &'static str,
}

/// Every `paper-api` `org.bukkit.*` source handled by this subsystem.
///
/// Each line is a real Java file in the pinned Canvas/Paper revision; the list
/// is kept in package order for review against `parity/inventory`.
pub fn sources() -> impl Iterator<Item = Source> {
    include_str!("sources.tsv")
        .lines()
        .filter(|line| !line.is_empty())
        .map(|path| Source { path })
}

#[cfg(test)]
mod tests;

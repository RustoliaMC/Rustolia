//! Native JVM API bridge. World-facing projections resolve through the active
//! session on each call. Detached API values never carry a mutable world reference.

#![forbid(unsafe_code)]

pub(super) mod admission;
pub(super) mod advancements;
pub mod blocks;
pub mod commands;
pub(crate) mod containers;
pub(crate) mod effects;
pub mod entities;
pub mod events;
pub mod lifecycle;
pub(crate) mod menus;
pub(crate) mod persistent_data;
pub(super) mod player_storage;
pub(super) mod players;
pub mod scheduling;
pub mod services;
pub(crate) mod tiles;
pub(crate) mod world;

pub(crate) fn visit_bytes(bytes: &[u8], visit: containers::VisitWord) -> Option<i32> {
    let length = i32::try_from(bytes.len()).ok()?;
    for (index, chunk) in bytes.chunks(8).enumerate() {
        let mut word = [0; 8];
        word[..chunk.len()].copy_from_slice(chunk);
        visit(length, (index * 8) as i32, i64::from_be_bytes(word));
    }
    Some(length)
}

#[cfg(test)]
mod tests;

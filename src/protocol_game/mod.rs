//! Minecraft Java 26.3 play-phase packet bodies and Protocol 777 registries.
//! Values are owned and packet decoding consumes exactly one unframed body.
#![forbid(unsafe_code)]

#[macro_use]
mod wire;
mod advancements;
mod clientbound;
mod debug_name;
mod items;
mod movement;
mod registry;
mod serverbound;
mod types;

pub use advancements::*;
pub use clientbound::*;
pub use debug_name::{debug_entity_display_name, debug_entity_name};
pub use items::*;
pub use movement::*;
pub use registry::*;
pub use serverbound::*;
pub use types::*;
pub use wire::{MAX_PACKET_BODY, PacketReader, PacketWriter, WireCodec};

pub const PROTOCOL_VERSION: u32 = 777;

#[cfg(test)]
mod tests;

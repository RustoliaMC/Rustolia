//! Bukkit block data from Canvas `0cb80d2c` and Paper `1f0289c0` (MC 26.3).
//!
//! The root traits represent `org.bukkit.block.data`. The specialized traits
//! are also available through [`types`], corresponding to the Java `type`
//! package. [`values`] contains the enum types and compatibility aliases.
//!
//! Implement [`BlockData`] for your server's block-data wrapper and implement
//! the applicable subtraits on that wrapper. The property methods use
//! [`BlockDataState`] and the material's [`BlockSchema`] for validation.
//! Server-dependent queries and transformations are supplied by the wrapper.
//!
//! ```
//! use rustolia_compat_models::bukkit_api_block_data::{BlockDataState, BlockSchema, Property};
//!
//! static CANDLE: BlockSchema = BlockSchema {
//!     material: "minecraft:candle",
//!     properties: &[
//!         Property::integer("candles", 1, 4, 1),
//!         Property::boolean("lit", false),
//!         Property::boolean("waterlogged", false),
//!     ],
//! };
//!
//! let data = BlockDataState::parse(&CANDLE, "candle[candles=3]")?;
//! assert_eq!(data.as_string(true), "minecraft:candle[candles=3]");
//! assert_eq!(data.as_string(false), "minecraft:candle[candles=3,lit=false,waterlogged=false]");
//! # Ok::<(), rustolia_compat_models::bukkit_api_block_data::BlockDataError>(())
//! ```

#![forbid(unsafe_code)]

mod interfaces;
mod parser;
mod state;
pub mod values;

pub use interfaces::*;
pub use state::{
    BlockDataError, BlockDataState, BlockSchema, Property, PropertyKind, PropertyValue,
};
pub use values::{
    Axis, BlockFace, BlockSupport, Instrument, Mirror, Note, Orientation, PistonMoveReaction,
    StructureRotation,
};

/// Block-specific interfaces in the Java `org.bukkit.block.data.type` package.
pub use interfaces::specialized as types;

/// Failure to parse, merge, or access a block-data state.
pub type Result<T> = std::result::Result<T, BlockDataError>;

#[cfg(test)]
mod tests;

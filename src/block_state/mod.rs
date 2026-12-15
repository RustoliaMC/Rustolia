//! Block property domains, canonical states, and block behavior helpers.

pub mod block_set;
pub mod block_state_properties;
pub mod enums;
pub mod pattern;
pub mod piston_math;
pub mod predicate;
pub mod property;
pub mod solid_debugger;
pub mod sounds;
pub mod state_definition;
pub mod state_holder;

pub use block_state_properties as BlockStateProperties;
pub use property::{BooleanProperty, EnumProperty, IntegerProperty, Property, PropertyKey};
pub use state_definition::StateDefinition;
pub use state_holder::StateHolder;

#[cfg(test)]
mod tests;

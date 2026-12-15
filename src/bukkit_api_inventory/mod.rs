//! Standalone Bukkit inventory contracts. Registry and world services enter through
//! explicit interfaces. Item metadata, recipe choices and component snapshots are owned.
#![forbid(unsafe_code)]

pub mod components;
pub mod inventory;
pub mod item;
pub mod meta;
pub mod recipe;
pub mod sources;
pub mod trim;
pub mod view;

pub use components::*;
pub use inventory::*;
pub use item::*;
pub use meta::*;
pub use recipe::*;
pub use sources::*;
pub use trim::*;
pub use view::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InventoryError {
    InvalidKey,
    InvalidMaterial,
    InvalidSlot(i32),
    InvalidSize,
    InvalidValue(&'static str),
    InvalidShape,
    UndefinedIngredient(u16),
    EmptyChoice,
    EmptyResult,
    TooManyIngredients,
    WrongInventoryType,
    InapplicableMeta,
    InvalidSerialization,
    MissingService(&'static str),
}

impl std::fmt::Display for InventoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for InventoryError {}

pub type InventoryResult<T> = Result<T, InventoryError>;

#[cfg(test)]
mod tests;

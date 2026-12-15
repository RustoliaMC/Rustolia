//! Rust-owned CraftBukkit inventory handles, item metadata snapshots, and recipe adapters.
//!
//! The inventory store is the mutation boundary. Handles identify live state and can be
//! retained by a view or plugin bridge. Item stacks and metadata returned by the store are
//! owned values. The caller supplies world interactions such as dropping a stack or opening
//! a network menu.
#![forbid(unsafe_code)]

mod components;
mod inventory;
mod item;
mod merchant;
mod meta;
mod recipe;
mod sources;
mod view;

pub use components::*;
pub use inventory::*;
pub use item::*;
pub use merchant::*;
pub use meta::*;
pub use recipe::*;
pub use sources::*;
pub use view::*;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum InventoryError {
    MissingInventory,
    MissingView,
    MissingMerchant,
    InvalidSlot(i32),
    InvalidSize(usize),
    WrongInventoryType,
    InvalidMaterial,
    InvalidComponent,
    InapplicableMeta,
    InvalidShape,
    UndefinedIngredient(char),
    EmptyIngredient,
    EmptyResult,
    InvalidRecipe,
    InvalidTrade,
    AlreadyTrading,
    NotCreatable,
    NotReachable,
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

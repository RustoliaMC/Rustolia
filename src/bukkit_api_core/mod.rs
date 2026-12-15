#![forbid(unsafe_code)]

//! Standalone Bukkit API values and host contracts for Canvas 26.3.

mod border;
mod catalog;
mod color;
mod contracts;
mod key;
mod location;
mod note;

pub mod plugin;
pub mod util;

pub use border::WorldBorderState;
pub use catalog::*;
pub use color::*;
pub use contracts::*;
pub use key::*;
pub use location::*;
pub use note::*;
pub use util::text::ChatColor;

#[cfg(test)]
mod tests;

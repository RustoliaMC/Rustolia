//! Command argument parsers and protocol 777 argument type information.

pub mod basic;
pub mod blocks;
pub mod coordinates;
pub mod item;
pub mod reader;
pub mod resources;
pub mod scoreboard;
pub mod selector;
pub mod slots;
pub mod wire;

pub use reader::{Reader, SyntaxError};

pub type Result<T> = std::result::Result<T, SyntaxError>;

pub trait Argument {
    type Output;

    fn parse(&self, reader: &mut Reader<'_>) -> Result<Self::Output>;
}

/// Marker for arguments whose consumed source text participates in signing.
pub trait SignedArgument: Argument {}

//! Canvas structure template codecs, pool composition, and processing.

pub mod alias;
pub mod block_entity_modifiers;
mod codec;
pub mod loader;
pub mod pools;
pub mod pos_tests;
pub mod processors;
pub mod rule_tests;

pub use codec::TemplateCodec;

#[cfg(test)]
mod tests;

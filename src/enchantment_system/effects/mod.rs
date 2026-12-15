//! Enchantment effect codecs and evaluation against entity and world services.

mod block_codec;
mod entity;
mod location;
mod value;

pub use entity::*;
pub use location::{
    AttributeModifier, AttributeOperation, EnchantmentAttributeEffect,
    EnchantmentLocationBasedEffect,
};
pub use value::*;

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AllOf<T> {
    pub effects: Vec<T>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct DamageImmunity {}

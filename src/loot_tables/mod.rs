//! Minecraft loot table definitions, validation, and evaluation.

mod codec;
pub mod enchanting;
pub mod entries;
pub mod functions;
pub mod manipulators;
pub mod params;
pub mod predicates;
pub mod slots;
pub mod table;
pub mod validation;

pub use params::{LootContextArg, LootContextParamSets, LootContextParams, LootParams, LootWorld};
pub use table::{LootPool, LootRegistry, LootStack, LootTable};
pub use validation::{
    LootContextUser, LootDataType, Validatable, ValidationContext, ValidationContextSource,
};

use crate::{
    loot_providers::{ContextIntProvider, Evaluation, Holder},
    random::RandomSource,
};
use serde_json::Value;
use std::io;

pub type IntProvider = Holder<ContextIntProvider>;
pub type FloatProvider = Holder<crate::loot_providers::ContextFloatProvider>;

#[derive(Clone, Debug, Default)]
pub struct IntLimit {
    pub min: Option<IntProvider>,
    pub max: Option<IntProvider>,
}

impl IntLimit {
    pub fn from_json(
        value: &Value,
        codecs: &impl crate::components::ComponentValueCodec,
    ) -> io::Result<Self> {
        let fields = codec::Fields::new(value)?;
        Ok(Self {
            min: fields.optional("min", |v| IntProvider::from_json(v, codecs))?,
            max: fields.optional("max", |v| IntProvider::from_json(v, codecs))?,
        })
    }

    pub fn range(min: i32, max: i32) -> Self {
        Self {
            min: Some(Holder::constant(min)),
            max: Some(Holder::constant(max)),
        }
    }

    pub fn lower_bound(min: i32) -> Self {
        Self {
            min: Some(Holder::constant(min)),
            max: None,
        }
    }

    pub fn upper_bound(max: i32) -> Self {
        Self {
            min: None,
            max: Some(Holder::constant(max)),
        }
    }

    pub fn clamp<R: RandomSource>(
        &self,
        input: i32,
        evaluation: &mut Evaluation<'_, R, LootParams<'_>>,
    ) -> io::Result<i32> {
        let min = self
            .min
            .as_ref()
            .map(|v| v.get(evaluation))
            .transpose()
            .map_err(codec::invalid)?;
        let max = self
            .max
            .as_ref()
            .map(|v| v.get(evaluation))
            .transpose()
            .map_err(codec::invalid)?;
        Ok(input
            .max(min.unwrap_or(i32::MIN))
            .min(max.unwrap_or(i32::MAX)))
    }
}

impl Validatable for IntLimit {
    fn validate(&self, context: &mut ValidationContext<'_>) {
        context.field("min", |ctx| self.min.as_ref().map(|v| ctx.provider(v)));
        context.field("max", |ctx| self.max.as_ref().map(|v| ctx.provider(v)));
    }
}

#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, HashSet},
    error::Error,
    fmt,
};

use crate::{
    environment_attributes::{AttributeValue, EnvironmentAttribute, Position},
    nbt::Compound,
    predicates::{entity::EntityView, world::BlockEntityView},
    random::RandomSource,
    triggers::loot::EntityTarget,
};

use super::{
    floats::{ContextFloatProvider, ContextFloatProviders},
    ints::{ContextIntProvider, ContextIntProviders},
    number::ProviderCondition,
};

/// Inputs owned by the caller's loot context. Conditions can evaluate additional
/// numbers through the same evaluation, sharing its random stream and cycle guard.
pub trait ProviderContext<R: RandomSource>: Sized {
    fn test_condition(
        &self,
        condition: &ProviderCondition,
        evaluation: &mut Evaluation<'_, R, Self>,
    ) -> bool;

    fn storage(&self, _id: &str) -> Option<&Compound> {
        None
    }
    fn entity(&self, _target: EntityTarget) -> Option<&dyn EntityView> {
        None
    }
    fn block_entity(&self) -> Option<&dyn BlockEntityView> {
        None
    }
    fn score_holder(&self, _target: EntityTarget) -> Option<&str> {
        None
    }
    fn score(&self, _holder: &str, _objective: &str) -> Option<i32> {
        None
    }
    fn enchantment_level(&self) -> Option<i32> {
        None
    }
    fn origin(&self) -> Option<Position> {
        None
    }

    fn attribute(
        &self,
        attribute: &EnvironmentAttribute,
        _origin: Option<Position>,
    ) -> AttributeValue {
        attribute.default_value()
    }
}

#[derive(Clone, Debug, Default)]
pub struct ProviderRegistry {
    pub floats: BTreeMap<String, ContextFloatProvider>,
    pub ints: BTreeMap<String, ContextIntProvider>,
    /// Tag members are registry keys in data pack order.
    pub float_tags: BTreeMap<String, Vec<String>>,
    pub int_tags: BTreeMap<String, Vec<String>>,
}

impl ProviderRegistry {
    pub fn vanilla() -> Self {
        Self {
            floats: ContextFloatProviders::bootstrap(),
            ints: ContextIntProviders::bootstrap(),
            ..Self::default()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EvaluationError {
    Overflow,
    DivisionByZero,
    InvalidPower,
    NonFinite,
    InvalidRandomBound(i32),
    MissingReference { registry: &'static str, id: String },
    RecursiveReference { registry: &'static str, id: String },
    InvalidAttribute(&'static str),
    InvalidEnchantmentLevel(i32),
}

impl EvaluationError {
    pub(super) fn arithmetic(&self) -> bool {
        matches!(
            self,
            Self::Overflow | Self::DivisionByZero | Self::InvalidPower | Self::NonFinite
        )
    }
}

impl fmt::Display for EvaluationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Overflow => f.write_str("integer overflow"),
            Self::DivisionByZero => f.write_str("division by zero"),
            Self::InvalidPower => f.write_str("undefined integer power"),
            Self::NonFinite => f.write_str("nonfinite float"),
            Self::InvalidRandomBound(bound) => write!(f, "invalid random bound {bound}"),
            Self::MissingReference { registry, id } => {
                write!(f, "missing {registry} reference {id}")
            }
            Self::RecursiveReference { registry, id } => {
                write!(f, "recursive {registry} reference {id}")
            }
            Self::InvalidAttribute(key) => write!(f, "invalid numeric value for {key}"),
            Self::InvalidEnchantmentLevel(level) => {
                write!(f, "invalid enchantment lookup level {level}")
            }
        }
    }
}

impl Error for EvaluationError {}

pub struct Evaluation<'a, R, C> {
    pub random: &'a mut R,
    pub context: &'a C,
    pub registry: &'a ProviderRegistry,
    active: HashSet<(&'static str, String)>,
}

impl<'a, R: RandomSource, C: ProviderContext<R>> Evaluation<'a, R, C> {
    pub fn new(random: &'a mut R, context: &'a C, registry: &'a ProviderRegistry) -> Self {
        Self {
            random,
            context,
            registry,
            active: HashSet::new(),
        }
    }

    pub(super) fn with_reference<T>(
        &mut self,
        registry: &'static str,
        id: &str,
        resolve: impl FnOnce(&mut Self) -> Result<T, EvaluationError>,
    ) -> Result<T, EvaluationError> {
        let key = (registry, id.to_owned());
        if !self.active.insert(key.clone()) {
            return Err(EvaluationError::RecursiveReference {
                registry,
                id: key.1,
            });
        }
        let result = resolve(self);
        self.active.remove(&key);
        result
    }

    pub(super) fn attribute(&self, attribute: &EnvironmentAttribute) -> AttributeValue {
        if attribute.positional {
            match self.context.origin() {
                Some(pos) => self.context.attribute(attribute, Some(pos)),
                None => attribute.default_value(),
            }
        } else {
            self.context.attribute(attribute, None)
        }
    }
}

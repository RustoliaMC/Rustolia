//! Predicates for block identity and selected property values.

use crate::registry::BlockState;

use super::property::{Property, PropertyKey};
use super::state_definition::StateDefinition;
use super::state_holder::{StateError, StateHolder};

#[derive(Clone, Debug)]
pub struct BlockPredicate<O> {
    block: O,
}

impl<O: PartialEq> BlockPredicate<O> {
    pub fn for_block(block: O) -> Self {
        Self { block }
    }

    pub fn test<S>(&self, input: Option<StateHolder<'_, O, S>>) -> bool {
        input.is_some_and(|state| state.owner() == &self.block)
    }
}

impl<O: AsRef<str>> BlockPredicate<O> {
    pub fn test_registry(&self, input: Option<&BlockState>) -> bool {
        input.is_some_and(|state| state.name == self.block.as_ref())
    }
}

type ValueTest<'a> = Box<dyn Fn(&str) -> bool + Send + Sync + 'a>;

pub struct BlockStatePredicate<'a, O, S = ()> {
    definition: &'a StateDefinition<O, S>,
    tests: Vec<(&'a PropertyKey, ValueTest<'a>)>,
}

impl<'a, O, S> BlockStatePredicate<'a, O, S> {
    pub fn for_block(definition: &'a StateDefinition<O, S>) -> Self {
        Self {
            definition,
            tests: Vec::new(),
        }
    }

    pub fn any(_input: Option<StateHolder<'_, O, S>>) -> bool {
        true
    }

    pub fn where_value<T: Copy + Send + Sync + 'a>(
        &mut self,
        property: &Property<T>,
        predicate: impl Fn(T) -> bool + Send + Sync + 'a,
    ) -> Result<&mut Self, StateError> {
        let key = self
            .definition
            .property(property.name())
            .filter(|&key| key == property.key())
            .ok_or(StateError::MissingProperty)?;
        let property = property.clone();
        let test: ValueTest<'a> =
            Box::new(move |value| property.parse(value).is_some_and(&predicate));
        if let Some((_, existing)) = self
            .tests
            .iter_mut()
            .find(|(candidate, _)| *candidate == key)
        {
            *existing = test;
        } else {
            self.tests.push((key, test));
        }
        Ok(self)
    }
}

impl<O: PartialEq, S> BlockStatePredicate<'_, O, S> {
    pub fn test(&self, input: Option<StateHolder<'_, O, S>>) -> bool {
        input.is_some_and(|state| {
            state.owner() == self.definition.owner()
                && self.tests.iter().all(|(key, test)| {
                    state.has_property(key) && state.serialized_value(key.name()).is_some_and(test)
                })
        })
    }
}

impl<O: AsRef<str>, S> BlockStatePredicate<'_, O, S> {
    pub fn test_registry(&self, input: Option<&BlockState>) -> bool {
        input.is_some_and(|state| {
            state.name == self.definition.owner().as_ref()
                && self.tests.iter().all(|(key, test)| {
                    state
                        .pairs()
                        .find(|(name, _)| *name == key.name())
                        .is_some_and(|(_, value)| test(value))
                })
        })
    }
}

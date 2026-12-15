//! Property lookups, state transitions, and encoding for canonical states.

use std::fmt;
use std::hash::{Hash, Hasher};

use serde_json::{Map, Value};

use super::property::{Property, PropertyKey};
use super::state_definition::StateDefinition;

pub const ID_TAG: &str = "id";
pub const PROPERTIES_TAG: &str = "properties";

#[derive(Debug)]
pub struct StateHolder<'a, O, S = ()> {
    definition: &'a StateDefinition<O, S>,
    index: usize,
}

impl<O, S> Copy for StateHolder<'_, O, S> {}

impl<O, S> Clone for StateHolder<'_, O, S> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<O, S> PartialEq for StateHolder<'_, O, S> {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.definition, other.definition) && self.index == other.index
    }
}

impl<O, S> Eq for StateHolder<'_, O, S> {}

impl<O, S> Hash for StateHolder<'_, O, S> {
    fn hash<H: Hasher>(&self, hasher: &mut H) {
        std::ptr::hash(self.definition, hasher);
        self.index.hash(hasher);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StateError {
    MissingProperty,
    InvalidValue,
}

impl fmt::Display for StateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MissingProperty => "property does not belong to the state",
            Self::InvalidValue => "value does not belong to the property",
        })
    }
}

impl std::error::Error for StateError {}

impl<'a, O, S> StateHolder<'a, O, S> {
    pub(super) fn new(definition: &'a StateDefinition<O, S>, index: usize) -> Self {
        Self { definition, index }
    }

    pub fn definition(self) -> &'a StateDefinition<O, S> {
        self.definition
    }

    pub fn owner(self) -> &'a O {
        self.definition.owner()
    }

    pub fn index(self) -> usize {
        self.index
    }

    pub fn data(self) -> &'a S {
        self.definition.data(self.index)
    }

    pub fn properties(self) -> &'a [PropertyKey] {
        self.definition.properties()
    }

    pub fn is_singleton_state(self) -> bool {
        self.definition.is_singleton_state()
    }

    pub fn has_property(self, key: &PropertyKey) -> bool {
        self.definition.slot(key).is_some()
    }

    pub fn optional_value<T: Copy>(self, property: &Property<T>) -> Option<T> {
        let slot = self.definition.slot(property.key())?;
        Some(property.possible_values()[self.definition.value_index(self.index, slot)])
    }

    pub fn value<T: Copy>(self, property: &Property<T>) -> Result<T, StateError> {
        self.optional_value(property)
            .ok_or(StateError::MissingProperty)
    }

    pub fn value_or<T: Copy>(self, property: &Property<T>, default: T) -> T {
        self.optional_value(property).unwrap_or(default)
    }

    pub fn serialized_values(self) -> impl ExactSizeIterator<Item = (&'a str, &'a str)> {
        self.properties()
            .iter()
            .enumerate()
            .map(move |(slot, property)| (property.name(), self.value_name_at(slot)))
    }

    pub fn serialized_value(self, name: &str) -> Option<&'a str> {
        Some(self.value_name_at(self.definition.property_slot(name)?))
    }

    pub fn set_value<T: Copy + Eq>(
        self,
        property: &Property<T>,
        value: T,
    ) -> Result<Self, StateError> {
        let slot = self
            .definition
            .slot(property.key())
            .ok_or(StateError::MissingProperty)?;
        self.set_at(slot, property.internal_index(value))
    }

    /// An absent property leaves the state unchanged. An invalid value for a
    /// property that belongs to this state is an error.
    pub fn try_set_value<T: Copy + Eq>(
        self,
        property: Option<&Property<T>>,
        value: T,
    ) -> Result<Self, StateError> {
        let Some(property) = property else {
            return Ok(self);
        };
        match self.definition.slot(property.key()) {
            Some(slot) => self.set_at(slot, property.internal_index(value)),
            None => Ok(self),
        }
    }

    pub fn parse_value(self, property: &PropertyKey, value: &str) -> Result<Self, StateError> {
        let index = property
            .parse_index(value)
            .ok_or(StateError::InvalidValue)?;
        let slot = self
            .definition
            .slot(property)
            .ok_or(StateError::MissingProperty)?;
        Ok(self.neighbor(slot, index))
    }

    pub fn cycle(self, property: &PropertyKey) -> Result<Self, StateError> {
        let slot = self
            .definition
            .slot(property)
            .ok_or(StateError::MissingProperty)?;
        let next =
            (self.definition.value_index(self.index, slot) + 1) % property.value_names().len();
        Ok(self.neighbor(slot, next))
    }

    pub fn neighbors(self, property: &PropertyKey) -> Option<impl ExactSizeIterator<Item = Self>> {
        let slot = self.definition.slot(property)?;
        Some((0..property.value_names().len()).map(move |index| self.neighbor(slot, index)))
    }

    pub fn encode_properties(self) -> Map<String, Value> {
        self.serialized_values()
            .map(|(name, value)| (name.into(), Value::String(value.into())))
            .collect()
    }

    pub fn encode_state(self, encode_owner: impl FnOnce(&O) -> Value) -> Map<String, Value> {
        let mut map = Map::new();
        map.insert(ID_TAG.into(), encode_owner(self.owner()));
        if !self.is_singleton_state() {
            map.insert(
                PROPERTIES_TAG.into(),
                Value::Object(self.encode_properties()),
            );
        }
        map
    }

    fn value_name_at(self, slot: usize) -> &'a str {
        &self.properties()[slot].value_names()[self.definition.value_index(self.index, slot)]
    }

    fn set_at(self, slot: usize, value: Option<usize>) -> Result<Self, StateError> {
        Ok(self.neighbor(slot, value.ok_or(StateError::InvalidValue)?))
    }

    fn neighbor(self, slot: usize, value: usize) -> Self {
        Self::new(
            self.definition,
            self.definition.neighbor_index(self.index, slot, value),
        )
    }
}

impl<O: fmt::Display, S> fmt::Display for StateHolder<'_, O, S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.owner())?;
        if !self.is_singleton_state() {
            f.write_str("[")?;
            for (index, (name, value)) in self.serialized_values().enumerate() {
                if index != 0 {
                    f.write_str(",")?;
                }
                write!(f, "{name}={value}")?;
            }
            f.write_str("]")?;
        }
        Ok(())
    }
}

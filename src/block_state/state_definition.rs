//! Construction and map codecs for a family of canonical states.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::{Map, Value};

use super::property::{Property, PropertyKey};
use super::state_holder::{ID_TAG, PROPERTIES_TAG, StateHolder};

#[derive(Debug)]
pub struct StateDefinition<O, S = ()> {
    owner: O,
    properties: Vec<PropertyKey>,
    strides: Vec<usize>,
    states: Vec<S>,
    default: usize,
}

#[derive(Debug)]
pub struct StateDefinitionBuilder<O> {
    owner: O,
    properties: BTreeMap<String, PropertyKey>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum DefinitionError {
    InvalidPropertyName(String),
    TooFewValues(String),
    InvalidValueName { property: String, value: String },
    DuplicateProperty(String),
    TooManyStates,
    DefaultOutOfBounds(usize),
}

impl fmt::Display for DefinitionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPropertyName(name) => write!(f, "invalid property name {name}"),
            Self::TooFewValues(name) => write!(f, "property {name} requires at least two values"),
            Self::InvalidValueName { property, value } => {
                write!(f, "invalid value name {value} for property {property}")
            }
            Self::DuplicateProperty(name) => write!(f, "duplicate property {name}"),
            Self::TooManyStates => f.write_str("too many possible states"),
            Self::DefaultOutOfBounds(index) => write!(f, "no possible state with index {index}"),
        }
    }
}

impl std::error::Error for DefinitionError {}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
}

impl<O> StateDefinitionBuilder<O> {
    pub fn new(owner: O) -> Self {
        Self {
            owner,
            properties: BTreeMap::new(),
        }
    }

    pub fn add<T>(&mut self, property: &Property<T>) -> Result<&mut Self, DefinitionError> {
        self.add_key(property.key())
    }

    pub fn add_key(&mut self, property: &PropertyKey) -> Result<&mut Self, DefinitionError> {
        let name = property.name();
        if !valid_name(name) {
            return Err(DefinitionError::InvalidPropertyName(name.into()));
        }
        if property.value_names().len() < 2 {
            return Err(DefinitionError::TooFewValues(name.into()));
        }
        for value in property.value_names() {
            if !valid_name(value) {
                return Err(DefinitionError::InvalidValueName {
                    property: name.into(),
                    value: value.clone(),
                });
            }
        }
        if self.properties.contains_key(name) {
            return Err(DefinitionError::DuplicateProperty(name.into()));
        }
        self.properties.insert(name.into(), property.clone());
        Ok(self)
    }

    pub fn create(self) -> Result<StateDefinition<O>, DefinitionError> {
        self.create_with(|_, _| ())
    }

    /// Calls the factory once per state, with keys in lexical order.
    pub fn create_with<S>(
        self,
        mut factory: impl FnMut(&O, &[(&str, &str)]) -> S,
    ) -> Result<StateDefinition<O, S>, DefinitionError> {
        let properties: Vec<_> = self.properties.into_values().collect();
        let mut strides = vec![0; properties.len()];
        let mut count = 1_usize;
        for (stride, property) in strides.iter_mut().zip(&properties).rev() {
            *stride = count;
            count = count
                .checked_mul(property.value_names().len())
                .filter(|&count| count <= i32::MAX as usize)
                .ok_or(DefinitionError::TooManyStates)?;
        }

        let mut states = Vec::new();
        states
            .try_reserve_exact(count)
            .map_err(|_| DefinitionError::TooManyStates)?;
        let mut values: Vec<(&str, &str)> = Vec::with_capacity(properties.len());
        for index in 0..count {
            values.clear();
            for (property, &stride) in properties.iter().zip(&strides) {
                let names = property.value_names();
                values.push((property.name(), &names[(index / stride) % names.len()]));
            }
            states.push(factory(&self.owner, &values));
        }

        Ok(StateDefinition {
            owner: self.owner,
            properties,
            strides,
            states,
            default: 0,
        })
    }
}

impl<O> StateDefinition<O> {
    pub fn builder(owner: O) -> StateDefinitionBuilder<O> {
        StateDefinitionBuilder::new(owner)
    }
}

impl<O, S> StateDefinition<O, S> {
    pub fn owner(&self) -> &O {
        &self.owner
    }

    pub fn properties(&self) -> &[PropertyKey] {
        &self.properties
    }

    pub fn property(&self, name: &str) -> Option<&PropertyKey> {
        self.property_slot(name).map(|slot| &self.properties[slot])
    }

    pub fn possible_states(&self) -> impl ExactSizeIterator<Item = StateHolder<'_, O, S>> {
        (0..self.states.len()).map(|index| StateHolder::new(self, index))
    }

    pub fn state(&self, index: usize) -> Option<StateHolder<'_, O, S>> {
        (index < self.states.len()).then(|| StateHolder::new(self, index))
    }

    pub fn any(&self) -> StateHolder<'_, O, S> {
        StateHolder::new(self, 0)
    }

    pub fn default_state(&self) -> StateHolder<'_, O, S> {
        StateHolder::new(self, self.default)
    }

    pub fn set_default(&mut self, index: usize) -> Result<(), DefinitionError> {
        if index >= self.states.len() {
            return Err(DefinitionError::DefaultOutOfBounds(index));
        }
        self.default = index;
        Ok(())
    }

    pub fn is_singleton_state(&self) -> bool {
        self.properties.is_empty()
    }

    /// Missing or invalid fields use the owner's default value independently.
    pub fn decode_properties(&self, map: &Map<String, Value>) -> StateHolder<'_, O, S> {
        let mut index = self.default;
        for (slot, property) in self.properties.iter().enumerate() {
            if let Some(value) = map
                .get(property.name())
                .and_then(Value::as_str)
                .and_then(|name| property.parse_index(name))
            {
                index = self.neighbor_index(index, slot, value);
            }
        }
        StateHolder::new(self, index)
    }

    pub(super) fn property_slot(&self, name: &str) -> Option<usize> {
        self.properties
            .binary_search_by(|key| key.name().cmp(name))
            .ok()
    }

    pub(super) fn slot(&self, key: &PropertyKey) -> Option<usize> {
        self.property_slot(key.name())
            .filter(|&slot| &self.properties[slot] == key)
    }

    pub(super) fn value_index(&self, state: usize, slot: usize) -> usize {
        (state / self.strides[slot]) % self.properties[slot].value_names().len()
    }

    // Each neighbor row is an arithmetic sequence. Its stride is shared by all
    // states and its base is the current index with that property's digit cleared.
    pub(super) fn neighbor_index(&self, state: usize, slot: usize, value: usize) -> usize {
        let stride = self.strides[slot];
        state - self.value_index(state, slot) * stride + value * stride
    }

    pub(super) fn data(&self, index: usize) -> &S {
        &self.states[index]
    }
}

/// Decode the owner-dispatched full state map. The caller supplies the owner codec.
pub fn decode_state<'a, O, S>(
    map: &Map<String, Value>,
    mut owner_definition: impl FnMut(&Value) -> Option<&'a StateDefinition<O, S>>,
) -> Option<StateHolder<'a, O, S>> {
    let definition = owner_definition(map.get(ID_TAG)?)?;
    Some(match map.get(PROPERTIES_TAG).and_then(Value::as_object) {
        Some(properties) => definition.decode_properties(properties),
        None => definition.default_state(),
    })
}

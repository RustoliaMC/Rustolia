use super::{
    ComponentValueCodec, DataComponentGetter, DataComponentHolder, DataComponentMap,
    DataComponentPatch, TypedDataComponent, invalid,
};
use crate::nbt::{Compound, Tag};
use serde_json::Value;
use std::io;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataComponentExactPredicate {
    pub(super) expected: Vec<TypedDataComponent>,
}

impl DataComponentExactPredicate {
    pub fn expect(component_type: &str, value: Tag) -> Self {
        Self {
            expected: vec![TypedDataComponent {
                component_type: component_type.to_owned(),
                value,
            }],
        }
    }

    pub fn all_of(components: &impl DataComponentHolder) -> Self {
        Self::some_of(components, components.components().map(|(key, _)| key))
            .expect("component holder enumerates unique keys")
    }

    pub fn some_of<'a>(
        components: &dyn DataComponentGetter,
        types: impl IntoIterator<Item = &'a str>,
    ) -> io::Result<Self> {
        let mut builder = Self::builder();
        for key in types {
            if let Some(value) = components.get(key) {
                builder.expect(key, value.clone())?;
            }
        }
        Ok(builder.build())
    }

    pub fn builder() -> ExactPredicateBuilder {
        ExactPredicateBuilder::default()
    }

    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        DataComponentMap::from_json(value, codecs).map(|map| Self::all_of(&map))
    }

    pub fn from_nbt(value: &Compound, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        DataComponentMap::from_nbt(value, codecs).map(|map| Self::all_of(&map))
    }

    pub fn to_nbt(&self, codecs: &impl ComponentValueCodec) -> io::Result<Compound> {
        let mut values = Compound::new();
        for entry in &self.expected {
            if codecs
                .component_type(&entry.component_type)
                .is_some_and(|ty| ty.is_transient())
            {
                continue;
            }
            if values
                .insert(entry.component_type.as_str(), entry.encode_value(codecs)?)
                .is_some()
            {
                return Err(invalid("duplicate exact component"));
            }
        }
        Ok(values)
    }

    pub fn matches(&self, components: &dyn DataComponentGetter) -> bool {
        self.expected.iter().all(|entry| {
            super::types::same_value(
                &entry.component_type,
                components.get(&entry.component_type),
                Some(&entry.value),
            )
        })
    }

    pub fn is_empty(&self) -> bool {
        self.expected.is_empty()
    }

    pub fn always_matches(&self) -> bool {
        self.is_empty()
    }

    pub fn as_patch(&self) -> DataComponentPatch {
        let mut patch = DataComponentPatch::default();
        for entry in &self.expected {
            patch.set(&entry.component_type, entry.value.clone());
        }
        patch
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = &TypedDataComponent> {
        self.expected.iter()
    }
}

#[derive(Default)]
pub struct ExactPredicateBuilder(DataComponentExactPredicate);

impl ExactPredicateBuilder {
    pub fn expect(&mut self, component_type: &str, value: Tag) -> io::Result<&mut Self> {
        if self
            .0
            .expected
            .iter()
            .any(|entry| entry.component_type == component_type)
        {
            return Err(invalid(format!(
                "predicate already has component {component_type}"
            )));
        }
        self.0.expected.push(TypedDataComponent {
            component_type: component_type.to_owned(),
            value,
        });
        Ok(self)
    }

    pub fn build(self) -> DataComponentExactPredicate {
        self.0
    }
}

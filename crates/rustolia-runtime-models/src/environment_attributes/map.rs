use std::collections::BTreeMap;

use super::modifier::{AttributeModifier, ModifierArgument, OperationId};
use super::{AttributeValue, CodecError, EnvironmentAttribute};

#[derive(Clone, Debug)]
pub struct Entry {
    attribute: &'static EnvironmentAttribute,
    modifier: AttributeModifier,
    argument: ModifierArgument,
}

impl PartialEq for Entry {
    fn eq(&self, other: &Self) -> bool {
        std::ptr::eq(self.attribute, other.attribute)
            && self.modifier == other.modifier
            && self.argument == other.argument
    }
}

impl Entry {
    pub fn new(
        attribute: &'static EnvironmentAttribute,
        modifier: AttributeModifier,
        argument: ModifierArgument,
    ) -> Result<Self, CodecError> {
        let kind = modifier
            .argument_type(attribute.attribute_type)
            .ok_or_else(|| {
                CodecError::new(format!(
                    "invalid modifier {} for {}",
                    modifier.as_str(),
                    attribute.key
                ))
            })?;
        if !kind.accepts(&argument) {
            return Err(CodecError::new(format!(
                "wrong argument type for {}",
                attribute.key
            )));
        }
        Ok(Self {
            attribute,
            modifier,
            argument,
        })
    }

    pub fn attribute(&self) -> &'static EnvironmentAttribute {
        self.attribute
    }

    pub fn modifier(&self) -> AttributeModifier {
        self.modifier
    }

    pub fn argument(&self) -> &ModifierArgument {
        &self.argument
    }

    pub fn apply_modifier(&self, subject: AttributeValue) -> AttributeValue {
        assert!(
            self.attribute.attribute_type.accepts(&subject),
            "subject type mismatch for {}",
            self.attribute.key
        );
        self.modifier.apply(subject, &self.argument)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnvironmentAttributeMap {
    entries: BTreeMap<&'static str, Entry>,
}

impl EnvironmentAttributeMap {
    pub const EMPTY: Self = Self {
        entries: BTreeMap::new(),
    };

    pub fn builder() -> EnvironmentAttributeMapBuilder {
        EnvironmentAttributeMapBuilder::default()
    }

    pub fn get(&self, attribute: &EnvironmentAttribute) -> Option<&Entry> {
        self.entries
            .get(attribute.key)
            .filter(|entry| std::ptr::eq(entry.attribute, attribute))
    }

    pub fn contains(&self, attribute: &EnvironmentAttribute) -> bool {
        self.get(attribute).is_some()
    }

    pub fn apply_modifier(
        &self,
        attribute: &EnvironmentAttribute,
        base: AttributeValue,
    ) -> AttributeValue {
        match self.get(attribute) {
            Some(entry) => entry.apply_modifier(base),
            None => base,
        }
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.values()
    }

    pub fn attributes(&self) -> impl Iterator<Item = &'static EnvironmentAttribute> {
        self.entries().map(Entry::attribute)
    }

    pub fn filter_syncable(&self) -> Self {
        Self {
            entries: self
                .entries
                .iter()
                .filter(|(_, entry)| entry.attribute.syncable)
                .map(|(&key, entry)| (key, entry.clone()))
                .collect(),
        }
    }

    pub fn validate_positional(&self) -> Result<(), CodecError> {
        let invalid: Vec<_> = self
            .attributes()
            .filter(|attribute| !attribute.positional)
            .map(|attribute| attribute.key)
            .collect();
        if invalid.is_empty() {
            Ok(())
        } else {
            Err(CodecError::new(format!(
                "attributes cannot be positional: {}",
                invalid.join(", ")
            )))
        }
    }
}

#[derive(Default)]
pub struct EnvironmentAttributeMapBuilder {
    map: EnvironmentAttributeMap,
}

impl EnvironmentAttributeMapBuilder {
    pub fn put_all(&mut self, map: &EnvironmentAttributeMap) -> &mut Self {
        self.map
            .entries
            .extend(map.entries.iter().map(|(&key, entry)| (key, entry.clone())));
        self
    }

    pub fn insert(&mut self, entry: Entry) -> &mut Self {
        self.map.entries.insert(entry.attribute.key, entry);
        self
    }

    pub fn modify(
        &mut self,
        attribute: &'static EnvironmentAttribute,
        modifier: AttributeModifier,
        argument: ModifierArgument,
    ) -> Result<&mut Self, CodecError> {
        let entry = Entry::new(attribute, modifier, argument)?;
        Ok(self.insert(entry))
    }

    pub fn set(
        &mut self,
        attribute: &'static EnvironmentAttribute,
        value: AttributeValue,
    ) -> Result<&mut Self, CodecError> {
        self.modify(
            attribute,
            OperationId::Override,
            ModifierArgument::Value(value),
        )
    }

    pub fn build(self) -> EnvironmentAttributeMap {
        self.map
    }
}

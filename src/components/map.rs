use super::{ComponentValueCodec, DataComponentPatch, identifier, invalid};
use crate::nbt::{Compound, Tag};
use serde_json::Value;
use std::{io, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedDataComponent<T = Tag> {
    pub component_type: String,
    pub value: T,
}

impl TypedDataComponent {
    pub fn apply_to(self, map: &mut super::PatchedDataComponentMap) {
        map.set(&self.component_type, Some(self.value));
    }

    pub fn encode_value(&self, codecs: &impl ComponentValueCodec) -> io::Result<Tag> {
        codecs.encode_persistent(&self.component_type, &self.value)
    }
}

pub trait DataComponentGetter {
    fn get(&self, component_type: &str) -> Option<&Tag>;

    fn get_or_default<'a>(&'a self, component_type: &str, default: &'a Tag) -> &'a Tag {
        self.get(component_type).unwrap_or(default)
    }

    fn get_typed(&self, component_type: &str) -> Option<TypedDataComponent<&Tag>> {
        Some(TypedDataComponent {
            component_type: component_type.to_owned(),
            value: self.get(component_type)?,
        })
    }

    fn has(&self, component_type: &str) -> bool {
        self.get(component_type).is_some()
    }
}

/// A component holder exposes its effective map.
pub trait DataComponentHolder: DataComponentGetter {
    fn components(&self) -> impl Iterator<Item = (&str, &Tag)>;

    fn all_of_type(&self, tag_id: u8) -> impl Iterator<Item = &Tag> {
        self.components()
            .filter_map(move |(_, value)| (value.id() == tag_id).then_some(value))
    }
}

#[derive(Clone, Debug, Default)]
pub struct DataComponentMap(Arc<Vec<(String, Tag)>>);

impl PartialEq for DataComponentMap {
    fn eq(&self, other: &Self) -> bool {
        self.len() == other.len()
            && self
                .iter()
                .all(|(key, value)| super::types::same_value(key, Some(value), other.get(key)))
    }
}
impl Eq for DataComponentMap {}

impl DataComponentGetter for DataComponentMap {
    fn get(&self, component_type: &str) -> Option<&Tag> {
        self.iter()
            .find_map(|(key, value)| (key == component_type).then_some(value))
    }
}

impl DataComponentHolder for DataComponentMap {
    fn components(&self) -> impl Iterator<Item = (&str, &Tag)> {
        self.iter()
    }
}

impl DataComponentMap {
    pub fn from_nbt(fields: &Compound, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let mut builder = Self::builder();
        for (key, value) in fields.iter() {
            let key = identifier(&String::from_utf16(key.as_utf16()).map_err(invalid)?)?;
            let value = codecs.decode_persistent(&key, value)?;
            if builder.0.iter().any(|(existing, _)| existing == &key) {
                return Err(invalid("duplicate component type"));
            }
            builder.0.push((key, value));
        }
        builder.build()
    }

    pub fn from_json(value: &Value, codecs: &impl ComponentValueCodec) -> io::Result<Self> {
        let fields = value
            .as_object()
            .ok_or_else(|| invalid("expected component map"))?;
        let mut builder = Self::builder();
        for (key, value) in fields {
            let key = identifier(key)?;
            let value = codecs.decode_json(&key, value)?;
            if builder.0.iter().any(|(existing, _)| existing == &key) {
                return Err(invalid("duplicate component type"));
            }
            builder.0.push((key, value));
        }
        builder.build()
    }

    pub fn to_nbt(&self, codecs: &impl ComponentValueCodec) -> io::Result<Compound> {
        let mut result = Compound::new();
        for (key, value) in self.iter() {
            if codecs
                .component_type(key)
                .is_some_and(|ty| ty.is_transient())
            {
                continue;
            }
            result.insert(key, codecs.encode_persistent(key, value)?);
        }
        Ok(result)
    }

    pub fn builder() -> DataComponentMapBuilder {
        DataComponentMapBuilder::default()
    }

    pub fn iter(&self) -> impl Iterator<Item = (&str, &Tag)> {
        self.0.iter().map(|(key, value)| (key.as_str(), value))
    }

    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.iter().map(|(key, _)| key)
    }

    pub fn len(&self) -> usize {
        self.0.len()
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn composite(prototype: &Self, overrides: &Self) -> Self {
        let mut builder = Self::builder();
        builder.add_all(prototype).add_all(overrides);
        Self(Arc::new(builder.0))
    }

    pub fn filter(&self, mut keep: impl FnMut(&str) -> bool) -> Self {
        Self(Arc::new(
            self.iter()
                .filter(|(key, _)| keep(key))
                .map(|(key, value)| (key.to_owned(), value.clone()))
                .collect(),
        ))
    }

    pub fn snapshot(components: &impl DataComponentHolder) -> Self {
        Self(Arc::new(
            components
                .components()
                .map(|(key, value)| (key.to_owned(), value.clone()))
                .collect(),
        ))
    }
}

type Validator = Box<dyn Fn(&DataComponentMap) -> io::Result<()>>;

#[derive(Default)]
pub struct DataComponentMapBuilder(Vec<(String, Tag)>, Vec<Validator>);

impl DataComponentMapBuilder {
    pub fn set(&mut self, component_type: &str, value: Option<Tag>) -> &mut Self {
        let existing = self.0.iter().position(|(key, _)| key == component_type);
        match (existing, value) {
            (Some(index), Some(value)) => self.0[index].1 = value,
            (Some(index), None) => {
                self.0.remove(index);
            }
            (None, Some(value)) => self.0.push((component_type.to_owned(), value)),
            (None, None) => {}
        }
        self
    }

    pub fn add_all(&mut self, source: &impl DataComponentHolder) -> &mut Self {
        for (key, value) in source.components() {
            self.set(key, Some(value.clone()));
        }
        self
    }

    pub fn add_validator(
        &mut self,
        validator: impl Fn(&DataComponentMap) -> io::Result<()> + 'static,
    ) -> &mut Self {
        self.1.push(Box::new(validator));
        self
    }

    pub fn build(&self) -> io::Result<DataComponentMap> {
        let result = DataComponentMap(Arc::new(self.0.clone()));
        for validator in &self.1 {
            validator(&result)?;
        }
        Ok(result)
    }
}

/// Borrow an existing inventory patch and resolve it against its item prototype.
pub struct SavedComponents<'a> {
    patch: &'a Compound,
    prototype: &'a dyn DataComponentGetter,
}

impl<'a> SavedComponents<'a> {
    pub fn new(patch: &'a Compound, prototype: &'a dyn DataComponentGetter) -> Self {
        Self { patch, prototype }
    }
}

impl DataComponentGetter for SavedComponents<'_> {
    fn get(&self, component_type: &str) -> Option<&Tag> {
        if self.patch.get(&format!("!{component_type}")).is_some() {
            None
        } else {
            self.patch
                .get(component_type)
                .or_else(|| self.prototype.get(component_type))
        }
    }
}

impl DataComponentGetter for Compound {
    fn get(&self, component_type: &str) -> Option<&Tag> {
        Compound::get(self, component_type)
    }
}

impl DataComponentGetter for (&DataComponentPatch, &DataComponentMap) {
    fn get(&self, component_type: &str) -> Option<&Tag> {
        self.0.get(self.1, component_type)
    }
}

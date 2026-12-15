//! Ordered registry sets. Like Paper's list-backed sets, they preserve duplicates.

use super::{
    Registry, RegistryBuilder, RegistryBuilderFactory, RegistryError, RegistryKey, Result, Tag,
    TypedKey, check_registry,
};

#[derive(Clone, Debug, PartialEq)]
pub struct RegistryKeySet<T>(KeySetContents<T>);

#[derive(Clone, Debug, PartialEq)]
enum KeySetContents<T> {
    Keys {
        registry: RegistryKey<T>,
        values: Vec<TypedKey<T>>,
    },
    Tag(Tag<T>),
}

impl<T> RegistryKeySet<T> {
    /// Copies the keys verbatim. As in Paper, keys can be unbound at creation.
    pub fn new(registry: RegistryKey<T>, keys: impl IntoIterator<Item = TypedKey<T>>) -> Self {
        Self(KeySetContents::Keys {
            registry,
            values: keys.into_iter().collect(),
        })
    }

    pub fn from_values<'a>(
        registry: &Registry<T>,
        values: impl IntoIterator<Item = &'a T>,
    ) -> Result<Self>
    where
        T: 'a,
    {
        let keys = values
            .into_iter()
            .map(|value| {
                registry.key_of(value).cloned().ok_or_else(|| {
                    RegistryError::UnregisteredValue(registry.registry_key().key().clone())
                })
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(Self::new(registry.registry_key().clone(), keys))
    }

    pub fn registry_key(&self) -> &RegistryKey<T> {
        match &self.0 {
            KeySetContents::Keys { registry, .. } => registry,
            KeySetContents::Tag(tag) => tag.registry_key(),
        }
    }

    pub fn values(&self) -> Result<std::borrow::Cow<'_, [TypedKey<T>]>> {
        match &self.0 {
            KeySetContents::Keys { values, .. } => Ok(std::borrow::Cow::Borrowed(values)),
            KeySetContents::Tag(tag) => Ok(std::borrow::Cow::Owned(tag.values()?.collect())),
        }
    }

    pub fn size(&self) -> Result<usize> {
        match &self.0 {
            KeySetContents::Keys { values, .. } => Ok(values.len()),
            KeySetContents::Tag(tag) => tag.size(),
        }
    }

    pub fn is_empty(&self) -> Result<bool> {
        Ok(self.size()? == 0)
    }

    pub fn contains(&self, key: &TypedKey<T>) -> Result<bool> {
        match &self.0 {
            KeySetContents::Keys { values, .. } => Ok(values.contains(key)),
            KeySetContents::Tag(tag) => tag.contains(key),
        }
    }

    pub fn resolve<'a>(&self, registry: &'a Registry<T>) -> Result<Vec<&'a T>> {
        check_registry(self.registry_key().key(), registry.registry_key().key())?;
        match &self.0 {
            KeySetContents::Keys { values, .. } => values
                .iter()
                .map(|key| {
                    // The set determines the lookup registry. Paper resolves each bare key.
                    registry
                        .get(key.key())
                        .ok_or_else(|| RegistryError::MissingEntry(key.key().clone()))
                })
                .collect(),
            KeySetContents::Tag(tag) => tag.resolve(registry),
        }
    }
}

impl<T> From<Tag<T>> for RegistryKeySet<T> {
    fn from(tag: Tag<T>) -> Self {
        Self(KeySetContents::Tag(tag))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RegistryValueSet<T> {
    registry: RegistryKey<T>,
    values: Vec<T>,
}

impl<T> RegistryValueSet<T> {
    /// Creates a set of anonymous values supplied by the caller.
    pub fn new(registry: RegistryKey<T>, values: impl IntoIterator<Item = T>) -> Self {
        Self {
            registry,
            values: values.into_iter().collect(),
        }
    }

    pub fn registry_key(&self) -> &RegistryKey<T> {
        &self.registry
    }

    pub fn values(&self) -> &[T] {
        &self.values
    }

    pub fn size(&self) -> usize {
        self.values.len()
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

impl<'a, T> IntoIterator for &'a RegistryValueSet<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.values.iter()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum RegistrySet<T> {
    Keys(RegistryKeySet<T>),
    Values(RegistryValueSet<T>),
}

impl<T> RegistrySet<T> {
    pub fn key_set(
        registry: RegistryKey<T>,
        keys: impl IntoIterator<Item = TypedKey<T>>,
    ) -> RegistryKeySet<T> {
        RegistryKeySet::new(registry, keys)
    }

    pub fn key_set_from_values<'a>(
        registry: &Registry<T>,
        values: impl IntoIterator<Item = &'a T>,
    ) -> Result<RegistryKeySet<T>>
    where
        T: 'a,
    {
        RegistryKeySet::from_values(registry, values)
    }

    pub fn value_set(
        registry: RegistryKey<T>,
        values: impl IntoIterator<Item = T>,
    ) -> RegistryValueSet<T> {
        RegistryValueSet::new(registry, values)
    }

    pub fn registry_key(&self) -> &RegistryKey<T> {
        match self {
            Self::Keys(set) => set.registry_key(),
            Self::Values(set) => set.registry_key(),
        }
    }

    pub fn size(&self) -> Result<usize> {
        match self {
            Self::Keys(set) => set.size(),
            Self::Values(set) => Ok(set.size()),
        }
    }

    pub fn is_empty(&self) -> Result<bool> {
        Ok(self.size()? == 0)
    }
}

impl<T> From<RegistryKeySet<T>> for RegistrySet<T> {
    fn from(set: RegistryKeySet<T>) -> Self {
        Self::Keys(set)
    }
}

impl<T> From<RegistryValueSet<T>> for RegistrySet<T> {
    fn from(set: RegistryValueSet<T>) -> Self {
        Self::Values(set)
    }
}

pub struct RegistryValueSetBuilder<'a, T, B> {
    registry_key: RegistryKey<T>,
    copy_from: Option<&'a Registry<T>>,
    values: Vec<T>,
    builder: std::marker::PhantomData<fn() -> B>,
}

impl<'a, T, B: RegistryBuilder<T>> RegistryValueSetBuilder<'a, T, B> {
    pub fn new(registry_key: RegistryKey<T>) -> Self {
        Self {
            registry_key,
            copy_from: None,
            values: Vec::new(),
            builder: std::marker::PhantomData,
        }
    }

    pub fn with_registry(registry: &'a Registry<T>) -> Self {
        Self {
            copy_from: Some(registry),
            ..Self::new(registry.registry_key().clone())
        }
    }

    pub fn add(
        &mut self,
        configure: impl FnOnce(&mut RegistryBuilderFactory<'_, T, B>) -> Result<()>,
    ) -> Result<&mut Self> {
        let mut factory = match self.copy_from {
            Some(registry) => RegistryBuilderFactory::with_registry(registry),
            None => RegistryBuilderFactory::new(self.registry_key.clone()),
        };
        configure(&mut factory)?;
        self.values.push(factory.build()?);
        Ok(self)
    }

    pub fn build(&self) -> RegistryValueSet<T>
    where
        T: Clone,
    {
        RegistryValueSet::new(self.registry_key.clone(), self.values.iter().cloned())
    }

    pub fn into_set(self) -> RegistryValueSet<T> {
        RegistryValueSet::new(self.registry_key, self.values)
    }
}

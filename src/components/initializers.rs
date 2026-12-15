use super::{DataComponentMap, DataComponentMapBuilder, invalid};
use crate::nbt::Tag;
use std::{collections::BTreeMap, io};

pub trait InitializationContext {
    type Element: Clone;

    fn registries(&self) -> Vec<&str>;
    fn elements(&self, registry: &str) -> Vec<(&str, Self::Element)>;
    fn bind_components(&mut self, element: &Self::Element, components: DataComponentMap);
}

type Initialize<C> = dyn Fn(&mut DataComponentMapBuilder, &C, &str) -> io::Result<()>;

pub struct ComponentInitializer<C>(Box<Initialize<C>>);

impl<C: 'static> ComponentInitializer<C> {
    pub fn new(
        run: impl Fn(&mut DataComponentMapBuilder, &C, &str) -> io::Result<()> + 'static,
    ) -> Self {
        Self(Box::new(run))
    }

    pub fn and_then(self, other: Self) -> Self {
        Self::new(move |builder, context, key| {
            (self.0)(builder, context, key)?;
            (other.0)(builder, context, key)
        })
    }

    pub fn add(self, component_type: impl Into<String>, value: Tag) -> Self {
        self.and_then(Self::single(component_type, move |_| Ok(value.clone())))
    }

    pub fn single(
        component_type: impl Into<String>,
        create: impl Fn(&C) -> io::Result<Tag> + 'static,
    ) -> Self {
        let component_type = component_type.into();
        Self::new(move |builder, context, _| {
            builder.set(&component_type, Some(create(context)?));
            Ok(())
        })
    }
}

pub struct DataComponentInitializers<C> {
    entries: Vec<(String, String, ComponentInitializer<C>)>,
}

impl<C> Default for DataComponentInitializers<C> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<C: InitializationContext> DataComponentInitializers<C> {
    pub fn add(&mut self, registry: &str, key: &str, initializer: ComponentInitializer<C>) {
        self.entries
            .push((registry.to_owned(), key.to_owned(), initializer));
    }

    pub fn build(&self, context: &C) -> io::Result<Vec<PendingComponents<C::Element>>> {
        let mut builders: BTreeMap<&str, BTreeMap<&str, DataComponentMapBuilder>> = context
            .registries()
            .into_iter()
            .map(|registry| (registry, BTreeMap::new()))
            .collect();
        for (registry, key, initializer) in &self.entries {
            let builder = builders
                .get_mut(registry.as_str())
                .ok_or_else(|| invalid(format!("unknown registry {registry}")))?
                .entry(key)
                .or_default();
            (initializer.0)(builder, context, key)?;
        }
        builders
            .into_iter()
            .map(|(registry, builders)| {
                let mut elements: BTreeMap<_, _> = context.elements(registry).into_iter().collect();
                let mut entries = Vec::with_capacity(elements.len());
                for (key, builder) in builders {
                    let element = elements
                        .remove(key)
                        .ok_or_else(|| invalid(format!("unknown {registry} entry {key}")))?;
                    entries.push((element, builder.build()?));
                }
                entries.extend(
                    elements
                        .into_values()
                        .map(|element| (element, DataComponentMap::default())),
                );
                Ok(PendingComponents {
                    registry: registry.to_owned(),
                    entries,
                })
            })
            .collect()
    }
}

pub struct PendingComponents<E> {
    pub registry: String,
    entries: Vec<(E, DataComponentMap)>,
}

impl<E> PendingComponents<E> {
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (&E, &DataComponentMap)> {
        self.entries.iter().map(|(element, map)| (element, map))
    }

    pub fn apply(&self, context: &mut impl InitializationContext<Element = E>) {
        for (element, map) in &self.entries {
            context.bind_components(element, map.clone());
        }
    }
}

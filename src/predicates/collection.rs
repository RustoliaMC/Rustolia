use super::{Ints, array, object, optional, required};
use serde_json::Value;
use std::io;

#[derive(Clone, Debug)]
pub struct CollectionContentsPredicate<P>(pub Vec<P>);

impl<P> CollectionContentsPredicate<P> {
    pub fn from_json(value: &Value, parse: impl Fn(&Value) -> io::Result<P>) -> io::Result<Self> {
        array(value)?
            .iter()
            .map(parse)
            .collect::<io::Result<_>>()
            .map(Self)
    }

    pub fn matches<T>(&self, elements: &[T], test: impl Fn(&P, &T) -> bool) -> bool {
        self.0
            .iter()
            .all(|predicate| elements.iter().any(|value| test(predicate, value)))
    }
}

#[derive(Clone, Debug)]
pub struct CollectionCountEntry<P> {
    pub test: P,
    pub count: Ints,
}

#[derive(Clone, Debug)]
pub struct CollectionCountsPredicate<P>(pub Vec<CollectionCountEntry<P>>);

impl<P> CollectionCountsPredicate<P> {
    pub fn from_json(value: &Value, parse: impl Fn(&Value) -> io::Result<P>) -> io::Result<Self> {
        array(value)?
            .iter()
            .map(|entry| {
                let fields = object(entry)?;
                Ok(CollectionCountEntry {
                    test: parse(required(fields, "test")?)?,
                    count: Ints::from_json(required(fields, "count")?)?,
                })
            })
            .collect::<io::Result<_>>()
            .map(Self)
    }

    pub fn matches<T>(&self, elements: &[T], test: impl Fn(&P, &T) -> bool) -> bool {
        self.0.iter().all(|entry| {
            entry.count.matches(
                elements
                    .iter()
                    .filter(|value| test(&entry.test, value))
                    .count() as i32,
            )
        })
    }
}

#[derive(Clone, Debug)]
pub struct CollectionPredicate<P> {
    pub contains: Option<CollectionContentsPredicate<P>>,
    pub count: Option<CollectionCountsPredicate<P>>,
    pub size: Option<Ints>,
}

impl<P> CollectionPredicate<P> {
    pub fn from_json(value: &Value, parse: impl Fn(&Value) -> io::Result<P>) -> io::Result<Self> {
        let fields = object(value)?;
        Ok(Self {
            contains: optional(fields, "contains", |value| {
                CollectionContentsPredicate::from_json(value, &parse)
            })?,
            count: optional(fields, "count", |value| {
                CollectionCountsPredicate::from_json(value, &parse)
            })?,
            size: optional(fields, "size", Ints::from_json)?,
        })
    }

    pub fn matches<T>(&self, elements: &[T], test: impl Fn(&P, &T) -> bool) -> bool {
        self.contains
            .as_ref()
            .is_none_or(|p| p.matches(elements, &test))
            && self
                .count
                .as_ref()
                .is_none_or(|p| p.matches(elements, &test))
            && self
                .size
                .is_none_or(|range| range.matches(elements.len().min(i32::MAX as usize) as i32))
    }
}

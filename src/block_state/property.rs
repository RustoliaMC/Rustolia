//! Typed properties and their ordered serialized value domains.

use std::fmt;
use std::sync::Arc;

/// An enum whose values have stable serialized names and declaration order.
pub trait EnumValue: Copy + Eq + 'static {
    const ALL: &'static [Self];

    fn serialized_name(self) -> &'static str;

    fn from_serialized_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .copied()
            .find(|v| v.serialized_name() == name)
    }
}

#[derive(Clone, Debug)]
pub struct Property<T> {
    key: PropertyKey,
    values: Arc<[T]>,
}

pub type BooleanProperty = Property<bool>;
pub type IntegerProperty = Property<i32>;
pub type EnumProperty<T> = Property<T>;

/// A type-erased reference to a property. Clones share its identity.
#[derive(Clone, Debug)]
pub struct PropertyKey(Arc<Domain>);

#[derive(Debug)]
struct Domain {
    name: String,
    names: Box<[String]>,
    integer_min: Option<i32>,
}

impl PartialEq for PropertyKey {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for PropertyKey {}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PropertyError {
    InvalidIntegerRange,
    EmptyEnum,
    DuplicateValueName,
}

impl fmt::Display for PropertyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::InvalidIntegerRange => "integer property requires 0 <= min < max",
            Self::EmptyEnum => "enum property requires at least one value",
            Self::DuplicateValueName => "enum property contains duplicate serialized names",
        })
    }
}

impl std::error::Error for PropertyError {}

impl PropertyKey {
    pub fn name(&self) -> &str {
        &self.0.name
    }

    pub fn value_names(&self) -> &[String] {
        &self.0.names
    }

    pub(super) fn parse_index(&self, name: &str) -> Option<usize> {
        if let Some(min) = self.0.integer_min {
            let index = usize::try_from(parse_java_int(name)?.checked_sub(min)?).ok()?;
            return (index < self.0.names.len()).then_some(index);
        }
        self.0.names.iter().position(|value| value == name)
    }
}

// Integer.parseInt accepts signed decimal numbers and BMP decimal digits.
fn parse_java_int(text: &str) -> Option<i32> {
    if text.is_ascii() {
        return text.parse().ok();
    }

    const ZEROES: [u32; 37] = [
        0x0030, 0x0660, 0x06f0, 0x07c0, 0x0966, 0x09e6, 0x0a66, 0x0ae6, 0x0b66, 0x0be6, 0x0c66,
        0x0ce6, 0x0d66, 0x0de6, 0x0e50, 0x0ed0, 0x0f20, 0x1040, 0x1090, 0x17e0, 0x1810, 0x1946,
        0x19d0, 0x1a80, 0x1a90, 0x1b50, 0x1bb0, 0x1c40, 0x1c50, 0xa620, 0xa8d0, 0xa900, 0xa9d0,
        0xa9f0, 0xaa50, 0xabf0, 0xff10,
    ];
    let (sign, digits) = match text.as_bytes().first()? {
        b'-' => (-1, &text[1..]),
        b'+' => (1, &text[1..]),
        _ => (1, text),
    };
    if digits.is_empty() {
        return None;
    }
    digits.chars().try_fold(0_i32, |value, c| {
        let c = u32::from(c);
        let zero = ZEROES.get(ZEROES.partition_point(|&zero| zero <= c).checked_sub(1)?)?;
        let digit = c - zero;
        (digit < 10)
            .then(|| value.checked_mul(10)?.checked_add(sign * digit as i32))
            .flatten()
    })
}

impl<T> Property<T> {
    fn new(
        name: impl Into<String>,
        values: impl Into<Arc<[T]>>,
        names: impl Into<Box<[String]>>,
        integer_min: Option<i32>,
    ) -> Self {
        Self {
            key: PropertyKey(Arc::new(Domain {
                name: name.into(),
                names: names.into(),
                integer_min,
            })),
            values: values.into(),
        }
    }

    pub fn key(&self) -> &PropertyKey {
        &self.key
    }

    pub fn name(&self) -> &str {
        self.key.name()
    }

    pub fn possible_values(&self) -> &[T] {
        &self.values
    }

    pub fn parse(&self, name: &str) -> Option<T>
    where
        T: Copy,
    {
        Some(self.values[self.key.parse_index(name)?])
    }
}

impl<T: Copy + Eq> Property<T> {
    pub fn internal_index(&self, value: T) -> Option<usize> {
        self.values.iter().position(|&candidate| candidate == value)
    }

    pub fn value_name(&self, value: T) -> Option<&str> {
        Some(&self.key.value_names()[self.internal_index(value)?])
    }

    pub fn value(&self, value: T) -> Option<PropertyValue<'_, T>> {
        Some(PropertyValue {
            property: self,
            index: self.internal_index(value)?,
        })
    }

    pub fn all_values(&self) -> impl ExactSizeIterator<Item = PropertyValue<'_, T>> {
        (0..self.values.len()).map(|index| PropertyValue {
            property: self,
            index,
        })
    }
}

impl<T> PartialEq for Property<T> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl<T> Eq for Property<T> {}

impl BooleanProperty {
    pub fn create(name: impl Into<String>) -> Self {
        Self::new(name, [true, false], ["true".into(), "false".into()], None)
    }
}

impl IntegerProperty {
    pub fn create(name: impl Into<String>, min: i32, max: i32) -> Result<Self, PropertyError> {
        if min < 0 || max <= min {
            return Err(PropertyError::InvalidIntegerRange);
        }
        Ok(Self::new(
            name,
            (min..=max).collect::<Vec<_>>(),
            (min..=max)
                .map(|value| value.to_string())
                .collect::<Vec<_>>(),
            Some(min),
        ))
    }

    pub fn min(&self) -> i32 {
        self.values[0]
    }

    pub fn max(&self) -> i32 {
        self.values[self.values.len() - 1]
    }
}

impl<T: EnumValue> EnumProperty<T> {
    pub fn create(name: impl Into<String>) -> Result<Self, PropertyError> {
        Self::with_values(name, T::ALL.iter().copied())
    }

    pub fn filtered(
        name: impl Into<String>,
        keep: impl FnMut(&T) -> bool,
    ) -> Result<Self, PropertyError> {
        Self::with_values(name, T::ALL.iter().copied().filter(keep))
    }

    pub fn with_values(
        name: impl Into<String>,
        values: impl IntoIterator<Item = T>,
    ) -> Result<Self, PropertyError> {
        let values: Vec<_> = values.into_iter().collect();
        if values.is_empty() {
            return Err(PropertyError::EmptyEnum);
        }
        let mut names = Vec::<String>::with_capacity(values.len());
        for value in &values {
            let name = value.serialized_name();
            if names.iter().any(|existing| existing == name) {
                return Err(PropertyError::DuplicateValueName);
            }
            names.push(name.into());
        }
        Ok(Self::new(name, values, names, None))
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PropertyValue<'a, T> {
    property: &'a Property<T>,
    index: usize,
}

impl<'a, T: Copy> PropertyValue<'a, T> {
    pub fn property(&self) -> &'a Property<T> {
        self.property
    }

    pub fn value(&self) -> T {
        self.property.values[self.index]
    }

    pub fn value_name(&self) -> &'a str {
        &self.property.key.value_names()[self.index]
    }
}

impl<T> fmt::Display for PropertyValue<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}={}",
            self.property.name(),
            self.property.key.value_names()[self.index]
        )
    }
}

//! Generated CraftBukkit block-state projections from Canvas 0cb80d2c / Paper 1f0289c0.
//!
//! The catalog maps Minecraft material IDs to the exact generated Java classes.
//! Use [`CraftBlockData`] for dynamic state access and [`TypedBlockData`] with a
//! marker from [`classes`] for the corresponding Bukkit [`interfaces`].
//! This module requires only the Rust standard library.
#![forbid(unsafe_code)]

mod catalog;
pub mod interfaces;
mod parser;
mod projection;
pub mod types;

pub use catalog::{CLASSES, class_by_name, class_for_material, classes};
pub use interfaces::Interface;
pub use types::{BlockFace, Note};

use std::{fmt, marker::PhantomData, ops::Deref, str::FromStr};

/// One generated CraftBukkit class and its Minecraft state schema.
#[derive(Debug)]
pub struct ClassDescriptor {
    pub name: &'static str,
    pub nms_class: &'static str,
    /// Interfaces declared directly by the generated Java class.
    pub interfaces: &'static [Interface],
    /// Complete state schema in Paper's serialization order.
    pub properties: &'static [PropertyDescriptor],
    /// Namespaced material IDs registered for this exact Java class.
    pub materials: &'static [&'static str],
}

impl ClassDescriptor {
    pub fn implements(&self, interface: Interface) -> bool {
        self.interfaces
            .iter()
            .any(|declared| declared.extends(interface))
    }

    pub fn property(&self, key: &str) -> Option<&'static PropertyDescriptor> {
        self.properties.iter().find(|property| property.key == key)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropertyDescriptor {
    pub key: &'static str,
    pub kind: PropertyKind,
    pub default: PropertyValue,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyKind {
    Boolean,
    Integer { min: i32, max: i32 },
    Enum(&'static [&'static str]),
}

impl PropertyKind {
    pub fn accepts(self, value: PropertyValue) -> bool {
        match (self, value) {
            (Self::Boolean, PropertyValue::Boolean(_)) => true,
            (Self::Integer { min, max }, PropertyValue::Integer(value)) => {
                (min..=max).contains(&value)
            }
            (Self::Enum(values), PropertyValue::Enum(value)) => values.contains(&value),
            _ => false,
        }
    }

    fn parse(self, text: &str) -> Option<PropertyValue> {
        match self {
            Self::Boolean => match text {
                "true" => Some(PropertyValue::Boolean(true)),
                "false" => Some(PropertyValue::Boolean(false)),
                _ => None,
            },
            Self::Integer { .. } => parser::parse_integer(text)
                .map(PropertyValue::Integer)
                .filter(|value| self.accepts(*value)),
            Self::Enum(values) => values
                .iter()
                .copied()
                .find(|value| *value == text)
                .map(PropertyValue::Enum),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyValue {
    Boolean(bool),
    Integer(i32),
    Enum(&'static str),
}

impl fmt::Display for PropertyValue {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Boolean(value) => value.fmt(out),
            Self::Integer(value) => value.fmt(out),
            Self::Enum(value) => value.fmt(out),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BlockDataError {
    UnknownMaterial(String),
    WrongClass {
        expected: &'static str,
        actual: &'static str,
    },
    UnknownProperty(String),
    DuplicateProperty(&'static str),
    InvalidValue {
        key: &'static str,
        value: String,
    },
    InvalidFace(BlockFace),
    InvalidIndex {
        index: i32,
        len: usize,
    },
    InvalidNote(i32),
    InvalidSyntax {
        offset: usize,
    },
    MergeRequiresParsedData,
    DifferentMaterial {
        expected: &'static str,
        actual: &'static str,
    },
}

impl fmt::Display for BlockDataError {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownMaterial(id) => write!(out, "unknown projected material {id:?}"),
            Self::WrongClass { expected, actual } => {
                write!(out, "expected {expected}, got {actual}")
            }
            Self::UnknownProperty(key) => write!(out, "unknown property {key:?}"),
            Self::DuplicateProperty(key) => write!(out, "duplicate property {key:?}"),
            Self::InvalidValue { key, value } => write!(out, "invalid value {value:?} for {key}"),
            Self::InvalidFace(face) => write!(out, "unsupported block face {face:?}"),
            Self::InvalidIndex { index, len } => write!(out, "index {index} is outside 0..{len}"),
            Self::InvalidNote(note) => write!(out, "note {note} is outside 0..=24"),
            Self::InvalidSyntax { offset } => {
                write!(out, "invalid block state syntax at byte {offset}")
            }
            Self::MergeRequiresParsedData => {
                out.write_str("merge input must come from string parsing")
            }
            Self::DifferentMaterial { expected, actual } => {
                write!(out, "expected {expected}, got {actual}")
            }
        }
    }
}

impl std::error::Error for BlockDataError {}

/// A complete material state with optional provenance from string parsing.
#[derive(Clone, Debug)]
pub struct CraftBlockData {
    material: &'static str,
    class: &'static ClassDescriptor,
    values: Vec<PropertyValue>,
    // Indices in parser insertion order. Some(empty) is a match-all for this material.
    parsed: Option<Vec<usize>>,
}

impl CraftBlockData {
    /// Create the exact default state for a material covered by the catalog.
    pub fn for_material(material: &str) -> Result<Self, BlockDataError> {
        let (material, class) = catalog::material_entry(material)
            .ok_or_else(|| BlockDataError::UnknownMaterial(material.into()))?;
        Ok(Self {
            material,
            class,
            values: class
                .properties
                .iter()
                .map(|property| property.default)
                .collect(),
            parsed: None,
        })
    }

    pub fn parse(input: &str) -> Result<Self, BlockDataError> {
        input.parse()
    }

    pub fn material(&self) -> &'static str {
        self.material
    }

    pub fn class(&self) -> &'static ClassDescriptor {
        self.class
    }

    pub fn get(&self, key: &str) -> Option<PropertyValue> {
        self.class
            .properties
            .iter()
            .position(|p| p.key == key)
            .map(|index| self.values[index])
    }

    /// A successful setter clears parser provenance, even if the value is unchanged.
    pub fn set(&mut self, key: &str, value: PropertyValue) -> Result<(), BlockDataError> {
        let (index, property) = self.property_index(key)?;
        if !property.kind.accepts(value) {
            return Err(BlockDataError::InvalidValue {
                key: property.key,
                value: value.to_string(),
            });
        }
        self.values[index] = value;
        self.parsed = None;
        Ok(())
    }

    /// Paper emits all properties in state order, or the specified subset in input order.
    pub fn get_as_string(&self, hide_unspecified: bool) -> String {
        self.state_string(hide_unspecified).to_string()
    }

    /// Match equality first, then apply any subset explicitly specified in `other`.
    pub fn matches(&self, other: &Self) -> bool {
        self.material == other.material
            && (self.values == other.values
                || other.parsed.as_ref().is_some_and(|indices| {
                    indices
                        .iter()
                        .all(|&index| self.values[index] == other.values[index])
                }))
    }

    /// Copy only the specified values from a parsed state of the same material.
    pub fn merge(&self, other: &Self) -> Result<Self, BlockDataError> {
        let indices = other
            .parsed
            .as_ref()
            .ok_or(BlockDataError::MergeRequiresParsedData)?;
        if self.material != other.material {
            return Err(BlockDataError::DifferentMaterial {
                expected: self.material,
                actual: other.material,
            });
        }
        let mut merged = self.clone();
        for &index in indices {
            merged.values[index] = other.values[index];
        }
        merged.parsed = None;
        Ok(merged)
    }

    /// Check the generated class once, then use its statically available interfaces.
    pub fn project<C: ProjectionClass>(self) -> Result<TypedBlockData<C>, BlockDataError> {
        if self.class.name != C::NAME {
            return Err(BlockDataError::WrongClass {
                expected: C::NAME,
                actual: self.class.name,
            });
        }
        Ok(TypedBlockData {
            data: self,
            class: PhantomData,
        })
    }

    fn property_index(
        &self,
        key: &str,
    ) -> Result<(usize, &'static PropertyDescriptor), BlockDataError> {
        self.class
            .properties
            .iter()
            .enumerate()
            .find(|(_, property)| property.key == key)
            .ok_or_else(|| BlockDataError::UnknownProperty(key.into()))
    }

    fn state_string(&self, hide_unspecified: bool) -> StateString<'_> {
        StateString {
            data: self,
            specified: if hide_unspecified {
                self.parsed.as_deref()
            } else {
                None
            },
        }
    }
}

impl FromStr for CraftBlockData {
    type Err = BlockDataError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        parser::parse(input)
    }
}

impl PartialEq for CraftBlockData {
    fn eq(&self, other: &Self) -> bool {
        self.material == other.material && self.values == other.values
    }
}

impl Eq for CraftBlockData {}

impl fmt::Display for CraftBlockData {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.state_string(false).fmt(out)
    }
}

struct StateString<'a> {
    data: &'a CraftBlockData,
    specified: Option<&'a [usize]>,
}

impl fmt::Display for StateString<'_> {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(self.data.material)?;
        let mut separator = '[';
        let mut write_property = |index: usize| -> fmt::Result {
            write!(
                out,
                "{separator}{}={}",
                self.data.class.properties[index].key, self.data.values[index]
            )?;
            separator = ',';
            Ok(())
        };
        match self.specified {
            Some(indices) => indices.iter().copied().try_for_each(&mut write_property)?,
            None => (0..self.data.values.len()).try_for_each(&mut write_property)?,
        }
        if separator == ',' {
            out.write_str("]")?;
        }
        Ok(())
    }
}

mod sealed {
    pub trait Class {}
}

/// Generated class markers are provided by [`classes`].
pub trait ProjectionClass: sealed::Class {
    const NAME: &'static str;
}

/// A material state whose generated wrapper class has been checked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedBlockData<C: ProjectionClass> {
    data: CraftBlockData,
    class: PhantomData<C>,
}

impl<C: ProjectionClass> TypedBlockData<C> {
    pub fn parse(input: &str) -> Result<Self, BlockDataError> {
        CraftBlockData::parse(input)?.project()
    }

    pub fn for_material(material: &str) -> Result<Self, BlockDataError> {
        CraftBlockData::for_material(material)?.project()
    }

    pub fn set(&mut self, key: &str, value: PropertyValue) -> Result<(), BlockDataError> {
        self.data.set(key, value)
    }

    pub fn into_inner(self) -> CraftBlockData {
        self.data
    }
}

impl<C: ProjectionClass> Deref for TypedBlockData<C> {
    type Target = CraftBlockData;

    fn deref(&self) -> &Self::Target {
        &self.data
    }
}

// Keep the dynamic container private so callers cannot replace it with another class.
impl<C: ProjectionClass> AsRef<CraftBlockData> for TypedBlockData<C> {
    fn as_ref(&self) -> &CraftBlockData {
        &self.data
    }
}

#[cfg(test)]
mod tests;

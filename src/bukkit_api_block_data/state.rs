use std::fmt;

use super::{BlockFace, Result, parser};

/// A block property's permitted values.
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
            (Self::Enum(choices), PropertyValue::Enum(value)) => choices.contains(&value),
            _ => false,
        }
    }

    pub(super) fn parse(self, text: &str) -> Option<PropertyValue> {
        let value = match self {
            Self::Boolean => PropertyValue::Boolean(text.parse().ok()?),
            Self::Integer { .. } => PropertyValue::Integer(parser::parse_integer(text)?),
            Self::Enum(choices) => {
                PropertyValue::Enum(choices.iter().copied().find(|&choice| choice == text)?)
            }
        };
        self.accepts(value).then_some(value)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PropertyValue {
    Boolean(bool),
    Integer(i32),
    Enum(&'static str),
}

impl fmt::Display for PropertyValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Boolean(value) => value.fmt(f),
            Self::Integer(value) => value.fmt(f),
            Self::Enum(value) => f.write_str(value),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Property {
    pub name: &'static str,
    pub kind: PropertyKind,
    pub default: PropertyValue,
    shared_key: Option<&'static str>,
}

impl Property {
    pub const fn boolean(name: &'static str, default: bool) -> Self {
        Self {
            name,
            kind: PropertyKind::Boolean,
            default: PropertyValue::Boolean(default),
            shared_key: None,
        }
    }

    pub const fn integer(name: &'static str, min: i32, max: i32, default: i32) -> Self {
        Self {
            name,
            kind: PropertyKind::Integer { min, max },
            default: PropertyValue::Integer(default),
            shared_key: None,
        }
    }

    pub const fn enumeration(
        name: &'static str,
        choices: &'static [&'static str],
        default: &'static str,
    ) -> Self {
        Self {
            name,
            kind: PropertyKind::Enum(choices),
            default: PropertyValue::Enum(default),
            shared_key: None,
        }
    }

    /// Identifies the same registered property in different material schemas.
    /// Give it the same key wherever the server shares the property definition.
    pub const fn with_shared_key(mut self, key: &'static str) -> Self {
        self.shared_key = Some(key);
        self
    }
}

/// A registered material and its properties in serialization order.
#[derive(Debug, PartialEq, Eq)]
pub struct BlockSchema {
    pub material: &'static str,
    pub properties: &'static [Property],
}

impl BlockSchema {
    pub fn property(&self, name: &str) -> Option<&Property> {
        self.properties
            .iter()
            .find(|property| property.name == name)
    }

    pub(super) fn index(&self, name: &str) -> Result<usize> {
        self.properties
            .iter()
            .position(|property| property.name == name)
            .ok_or_else(|| BlockDataError::UnknownProperty(name.into()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub enum BlockDataError {
    InvalidMaterial(String),
    InvalidSchema(&'static str),
    UnknownProperty(String),
    DuplicateProperty(&'static str),
    InvalidValue {
        property: &'static str,
        value: String,
    },
    InvalidFace(BlockFace),
    InvalidIndex {
        index: i32,
        count: i32,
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
    IncompatibleSchema(&'static str),
}

impl fmt::Display for BlockDataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidMaterial(material) => write!(f, "invalid material {material:?}"),
            Self::InvalidSchema(property) => {
                write!(f, "invalid property definition for {property:?}")
            }
            Self::UnknownProperty(property) => write!(f, "unknown property {property:?}"),
            Self::DuplicateProperty(property) => write!(f, "duplicate property {property:?}"),
            Self::InvalidValue { property, value } => {
                write!(f, "invalid value {value:?} for {property}")
            }
            Self::InvalidFace(face) => write!(f, "unsupported block face {face:?}"),
            Self::InvalidIndex { index, count } => write!(f, "index {index} is outside 0..{count}"),
            Self::InvalidNote(id) => write!(f, "note {id} is outside 0..=24"),
            Self::InvalidSyntax { offset } => {
                write!(f, "invalid block data syntax at byte {offset}")
            }
            Self::MergeRequiresParsedData => {
                f.write_str("merge requires unmodified data created by parsing")
            }
            Self::DifferentMaterial { expected, actual } => {
                write!(f, "expected {expected}, got {actual}")
            }
            Self::IncompatibleSchema(material) => {
                write!(f, "incompatible block schemas for {material}")
            }
        }
    }
}

impl std::error::Error for BlockDataError {}

/// A material state with optional provenance from string parsing.
#[derive(Clone, Debug)]
pub struct BlockDataState {
    schema: &'static BlockSchema,
    values: Vec<PropertyValue>,
    specified: Option<Vec<usize>>,
}

impl BlockDataState {
    /// Creates the configured default state for the material.
    pub fn new(schema: &'static BlockSchema) -> Result<Self> {
        let valid_token = |text: &str| {
            !text.is_empty()
                && text
                    .bytes()
                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'_')
        };
        if !parser::valid_material(schema.material) {
            return Err(BlockDataError::InvalidMaterial(schema.material.into()));
        }
        for (i, property) in schema.properties.iter().enumerate() {
            let valid_choices = match property.kind {
                PropertyKind::Enum(choices) => choices.iter().enumerate().all(|(index, choice)| {
                    valid_token(choice) && !choices[..index].contains(choice)
                }),
                _ => true,
            };
            if !valid_token(property.name)
                || !valid_choices
                || !property.kind.accepts(property.default)
                || schema.properties[..i]
                    .iter()
                    .any(|prior| prior.name == property.name)
            {
                return Err(BlockDataError::InvalidSchema(property.name));
            }
        }
        Ok(Self {
            schema,
            values: schema
                .properties
                .iter()
                .map(|property| property.default)
                .collect(),
            specified: None,
        })
    }

    /// Parses Bukkit's block-data string for this material. Unspecified properties
    /// use the schema defaults, and explicit properties retain their input order.
    pub fn parse(schema: &'static BlockSchema, input: &str) -> Result<Self> {
        let mut state = Self::new(schema)?;
        let entries = parser::parse(schema, input)?;
        let mut specified = Vec::with_capacity(entries.len());
        for (index, value) in entries {
            state.values[index] = value;
            specified.push(index);
        }
        state.specified = Some(specified);
        Ok(state)
    }

    pub const fn schema(&self) -> &'static BlockSchema {
        self.schema
    }

    pub fn get(&self, name: &str) -> Result<PropertyValue> {
        Ok(self.values[self.schema.index(name)?])
    }

    /// An accepted write clears parse provenance. A rejected write leaves the
    /// state and its provenance intact.
    pub fn set(&mut self, name: &str, value: PropertyValue) -> Result<()> {
        let index = self.schema.index(name)?;
        let property = &self.schema.properties[index];
        if !property.kind.accepts(value) {
            return Err(BlockDataError::InvalidValue {
                property: property.name,
                value: value.to_string(),
            });
        }
        self.values[index] = value;
        self.specified = None;
        Ok(())
    }

    pub fn as_string(&self, hide_unspecified: bool) -> String {
        let mut text = String::from(self.schema.material);
        if let Some(indices) = self.specified.as_deref().filter(|_| hide_unspecified) {
            self.write_properties(&mut text, indices.iter().copied());
        } else {
            self.write_properties(&mut text, 0..self.values.len());
        }
        text
    }

    fn write_properties(&self, text: &mut String, indices: impl IntoIterator<Item = usize>) {
        let mut separator = '[';
        for index in indices {
            text.push(separator);
            text.push_str(self.schema.properties[index].name);
            text.push('=');
            text.push_str(&self.values[index].to_string());
            separator = ',';
        }
        if separator == ',' {
            text.push(']');
        }
    }

    /// Returns an independent state with only the explicitly parsed properties
    /// from `other` applied.
    pub fn merge(&self, other: &Self) -> Result<Self> {
        let specified = other
            .specified
            .as_ref()
            .ok_or(BlockDataError::MergeRequiresParsedData)?;
        if self.schema.material != other.schema.material {
            return Err(BlockDataError::DifferentMaterial {
                expected: self.schema.material,
                actual: other.schema.material,
            });
        }
        if self.schema != other.schema {
            return Err(BlockDataError::IncompatibleSchema(self.schema.material));
        }
        let mut merged = self.clone();
        for &index in specified {
            merged.values[index] = other.values[index];
        }
        merged.specified = None;
        Ok(merged)
    }

    /// Uses exact state equality first, then checks the parsed subset in `other`.
    /// This comparison is directional.
    pub fn matches(&self, other: Option<&Self>) -> bool {
        other.is_some_and(|other| {
            self.schema == other.schema
                && (self == other
                    || other.specified.as_ref().is_some_and(|indices| {
                        indices
                            .iter()
                            .all(|&index| self.values[index] == other.values[index])
                    }))
        })
    }

    /// Copies properties shared by both materials. A cross-material property
    /// must have a common registration key and the same allowed values.
    pub fn copy_to(&self, other: &mut Self) {
        let same_material = self.schema == other.schema;
        let mut changed = false;
        for (property, &value) in self.schema.properties.iter().zip(&self.values) {
            let Some((index, target)) = other
                .schema
                .properties
                .iter()
                .enumerate()
                .find(|(_, target)| target.name == property.name)
            else {
                continue;
            };
            let shared = property.shared_key.is_some()
                && property.shared_key == target.shared_key
                && property.kind == target.kind;
            if (same_material || shared) && other.values[index] != value {
                other.values[index] = value;
                changed = true;
            }
        }
        if changed {
            other.specified = None;
        }
    }
}

impl PartialEq for BlockDataState {
    fn eq(&self, other: &Self) -> bool {
        self.schema == other.schema && self.values == other.values
    }
}

impl Eq for BlockDataState {}

impl fmt::Display for BlockDataState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.as_string(false))
    }
}

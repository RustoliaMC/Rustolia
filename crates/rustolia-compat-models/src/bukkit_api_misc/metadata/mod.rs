//! `org.bukkit.metadata` metadata value and store contracts.
//!
//! [`MetadataValue`] is a dynamic value with primitive coercions. Java throws a
//! `MetadataConversionException` on a failed conversion; here coercions return a
//! [`Result`] so callers can handle it. [`MetadataStoreBase`] keeps values per
//! subject and owning-plugin exactly like the Java store.

use std::collections::HashMap;

/// A dynamic metadata value (`MetadataValue`).
///
/// `value` holds the raw object modelled as an enum so the numeric and boolean
/// coercions can be computed exactly as `NumberConversions` does in Java.
#[derive(Clone, Debug, PartialEq)]
pub enum MetadataValue {
    /// A null value.
    Null,
    Bool(bool),
    I32(i32),
    I64(i64),
    F64(f64),
    Str(String),
}

impl MetadataValue {
    pub fn as_int(&self) -> Result<i32, MetadataConversionError> {
        Ok(self.as_long()? as i32)
    }

    pub fn as_float(&self) -> Result<f32, MetadataConversionError> {
        Ok(self.as_double()? as f32)
    }

    pub fn as_double(&self) -> Result<f64, MetadataConversionError> {
        Ok(match self {
            MetadataValue::Null => 0.0,
            MetadataValue::Bool(value) => {
                if *value {
                    1.0
                } else {
                    0.0
                }
            }
            MetadataValue::I32(value) => *value as f64,
            MetadataValue::I64(value) => *value as f64,
            MetadataValue::F64(value) => *value,
            MetadataValue::Str(value) => value
                .parse::<f64>()
                .map_err(|_| MetadataConversionError(self.as_string()))?,
        })
    }

    pub fn as_long(&self) -> Result<i64, MetadataConversionError> {
        Ok(self.as_double()? as i64)
    }

    pub fn as_short(&self) -> Result<i16, MetadataConversionError> {
        Ok(self.as_int()? as i16)
    }

    pub fn as_byte(&self) -> Result<i8, MetadataConversionError> {
        Ok(self.as_int()? as i8)
    }

    pub fn as_boolean(&self) -> bool {
        match self {
            MetadataValue::Null => false,
            MetadataValue::Bool(value) => *value,
            _ => !self.as_string().is_empty(),
        }
    }

    /// The string form; a null value renders as the empty string.
    pub fn as_string(&self) -> String {
        match self {
            MetadataValue::Null => String::new(),
            MetadataValue::Bool(value) => value.to_string(),
            MetadataValue::I32(value) => value.to_string(),
            MetadataValue::I64(value) => value.to_string(),
            MetadataValue::F64(value) => value.to_string(),
            MetadataValue::Str(value) => value.clone(),
        }
    }
}

/// Raised when a metadata value cannot be coerced (Java's
/// `MetadataConversionException`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MetadataConversionError(pub String);

/// Raised when a lazy value's evaluation fails (Java's
/// `MetadataEvaluationException`).
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MetadataEvaluationError(pub String);

/// `LazyMetadataValue.CacheStrategy`: how a lazy value caches its evaluation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CacheStrategy {
    CacheAfterFirstEval,
    NeverCache,
    CacheEternally,
}

/// `MetadataStoreBase`: metadata values keyed by `subject:key` and owning
/// plugin. A subject is an opaque string id here.
#[derive(Clone, Debug, Default)]
pub struct MetadataStoreBase {
    entries: HashMap<String, HashMap<String, MetadataValue>>,
}

impl MetadataStoreBase {
    pub fn new() -> Self {
        Self::default()
    }

    fn disambiguate(subject: &str, key: &str) -> String {
        format!("{subject}:{key}")
    }

    /// `setMetadata`: store `value` for `subject`/`key` owned by `plugin`.
    pub fn set_metadata(&mut self, subject: &str, key: &str, plugin: &str, value: MetadataValue) {
        let entry = self
            .entries
            .entry(Self::disambiguate(subject, key))
            .or_default();
        entry.insert(plugin.to_string(), value);
    }

    /// `getMetadata`: the values stored for `subject`/`key`.
    pub fn get_metadata(&self, subject: &str, key: &str) -> Vec<MetadataValue> {
        match self.entries.get(&Self::disambiguate(subject, key)) {
            Some(entry) => entry.values().cloned().collect(),
            None => Vec::new(),
        }
    }

    /// `hasMetadata`: whether any plugin stored a value for `subject`/`key`.
    pub fn has_metadata(&self, subject: &str, key: &str) -> bool {
        self.entries.contains_key(&Self::disambiguate(subject, key))
    }

    /// `removeMetadata`: drop the value stored by `plugin`.
    pub fn remove_metadata(&mut self, subject: &str, key: &str, plugin: &str) {
        let disambiguated = Self::disambiguate(subject, key);
        if let Some(entry) = self.entries.get_mut(&disambiguated) {
            entry.remove(plugin);
            if entry.is_empty() {
                self.entries.remove(&disambiguated);
            }
        }
    }

    /// `removeAll`: drop every value owned by `plugin`.
    pub fn remove_all(&mut self, plugin: &str) {
        let keys: Vec<String> = self
            .entries
            .iter()
            .filter(|(_, entry)| entry.contains_key(plugin))
            .map(|(key, _)| key.clone())
            .collect();
        for key in keys {
            if let Some(entry) = self.entries.get_mut(&key) {
                entry.remove(plugin);
                if entry.is_empty() {
                    self.entries.remove(&key);
                }
            }
        }
    }
}

/// `Metadatable`: an object with its own metadata accessors.
pub trait Metadatable {
    fn set_metadata(&mut self, key: &str, value: MetadataValue);
    fn get_metadata(&self, key: &str) -> Vec<MetadataValue>;
    fn has_metadata(&self, key: &str) -> bool;
    fn remove_metadata(&mut self, key: &str, plugin: &str);
}

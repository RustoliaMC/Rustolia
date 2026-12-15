//! Ordered configuration sections, typed reads, and default values.
pub mod file;
pub mod serialization;

use serialization::SerializedValue;
use std::fmt;

pub type Comments = Vec<Option<String>>;
pub type ValueMap = Vec<(String, Value)>;

#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Null,
    Boolean(bool),
    Int(i32),
    Long(i64),
    Double(f64),
    String(String),
    List(Vec<Value>),
    Map(ValueMap),
    Section(MemorySection),
    Serialized(SerializedValue),
}

macro_rules! value_from {
    ($($ty:ty => $variant:ident),+ $(,)?) => {$(
        impl From<$ty> for Value {
            fn from(value: $ty) -> Self { Self::$variant(value) }
        }
    )+};
}
value_from!(bool => Boolean, i32 => Int, i64 => Long, f64 => Double, String => String, Vec<Value> => List, MemorySection => Section, SerializedValue => Serialized);
impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self::String(value.into())
    }
}

impl Value {
    pub fn as_str(&self) -> Option<&str> {
        if let Self::String(value) = self {
            Some(value)
        } else {
            None
        }
    }
    pub fn as_bool(&self) -> Option<bool> {
        if let Self::Boolean(value) = self {
            Some(*value)
        } else {
            None
        }
    }
    pub fn as_i32(&self) -> Option<i32> {
        match self {
            Self::Int(v) => Some(*v),
            Self::Long(v) => Some(*v as i32),
            Self::Double(v) => Some(*v as i32),
            _ => None,
        }
    }
    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Int(v) => Some(i64::from(*v)),
            Self::Long(v) => Some(*v),
            Self::Double(v) => Some(*v as i64),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Int(v) => Some(f64::from(*v)),
            Self::Long(v) => Some(*v as f64),
            Self::Double(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_list(&self) -> Option<&[Value]> {
        if let Self::List(value) = self {
            Some(value)
        } else {
            None
        }
    }
    pub fn as_serializable<T: 'static>(&self) -> Option<&T> {
        if let Self::Serialized(value) = self {
            value.downcast_ref()
        } else {
            None
        }
    }
    pub(super) fn as_text(&self) -> Option<String> {
        match self {
            Self::Null => None,
            Self::String(value) => Some(value.clone()),
            Self::Boolean(value) => Some(value.to_string()),
            Self::Int(value) => Some(value.to_string()),
            Self::Long(value) => Some(value.to_string()),
            Self::Double(value) => Some(java_double_text(*value)),
            Self::List(value) => Some(format!(
                "[{}]",
                value
                    .iter()
                    .map(|value| value.as_text().unwrap_or_else(|| "null".into()))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            Self::Map(value) => Some(format!(
                "{{{}}}",
                value
                    .iter()
                    .map(|(key, value)| format!(
                        "{key}={}",
                        value.as_text().unwrap_or_else(|| "null".into())
                    ))
                    .collect::<Vec<_>>()
                    .join(", ")
            )),
            Self::Section(_) => Some("MemorySection".into()),
            Self::Serialized(value) => Some(format!("{:?}", value)),
        }
    }
}

fn java_double_text(value: f64) -> String {
    if value.is_nan() {
        return "NaN".into();
    }
    if value.is_infinite() {
        return if value.is_sign_negative() {
            "-Infinity"
        } else {
            "Infinity"
        }
        .into();
    }
    if value != 0.0 && !(0.001..10_000_000.0).contains(&value.abs()) {
        let scientific = format!("{value:E}");
        if let Some((mantissa, exponent)) = scientific.split_once('E')
            && !mantissa.contains('.')
        {
            return format!("{mantissa}.0E{exponent}");
        }
        return scientific;
    }
    if value.fract() == 0.0 {
        format!("{value:.1}")
    } else {
        value.to_string()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SectionPathData {
    pub value: Value,
    pub comments: Comments,
    pub inline_comments: Comments,
}
impl SectionPathData {
    pub fn new(value: Value) -> Self {
        Self {
            value,
            comments: Vec::new(),
            inline_comments: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemorySection {
    entries: Vec<(String, SectionPathData)>,
}
impl MemorySection {
    pub fn entries(&self) -> impl Iterator<Item = (&str, &SectionPathData)> {
        self.entries.iter().map(|(key, data)| (key.as_str(), data))
    }
    fn entry(&self, key: &str) -> Option<&SectionPathData> {
        self.entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, entry)| entry)
    }
    fn entry_mut(&mut self, key: &str) -> Option<&mut SectionPathData> {
        self.entries
            .iter_mut()
            .find(|(name, _)| name == key)
            .map(|(_, entry)| entry)
    }
    fn put(&mut self, key: &str, value: Value, preserve_comments: bool) -> &mut SectionPathData {
        let index = match self.entries.iter().position(|(name, _)| name == key) {
            Some(index) => {
                if preserve_comments {
                    self.entries[index].1.value = value;
                } else {
                    self.entries[index].1 = SectionPathData::new(value);
                }
                index
            }
            None => {
                self.entries.push((key.into(), SectionPathData::new(value)));
                self.entries.len() - 1
            }
        };
        &mut self.entries[index].1
    }
    fn descend(&self, path: &[&str]) -> Option<&Self> {
        let mut section = self;
        for key in path {
            let Value::Section(next) = &section.entry(key)?.value else {
                return None;
            };
            section = next;
        }
        Some(section)
    }
    fn descend_mut(&mut self, path: &[&str]) -> Option<&mut Self> {
        let mut section = self;
        for key in path {
            let Value::Section(next) = &mut section.entry_mut(key)?.value else {
                return None;
            };
            section = next;
        }
        Some(section)
    }
    fn ensure(&mut self, path: &[&str]) -> Option<&mut Self> {
        let mut section = self;
        for key in path {
            let index = match section.entries.iter().position(|(name, _)| name == key) {
                Some(index) => index,
                None => {
                    section.entries.push((
                        (*key).into(),
                        SectionPathData::new(Value::Section(Self::default())),
                    ));
                    section.entries.len() - 1
                }
            };
            let entry = &mut section.entries[index].1;
            if !matches!(entry.value, Value::Section(_)) {
                *entry = SectionPathData::new(Value::Section(Self::default()));
            }
            let Value::Section(next) = &mut entry.value else {
                return None;
            };
            section = next;
        }
        Some(section)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ConfigurationOptions {
    pub path_separator: char,
    pub copy_defaults: bool,
}
impl Default for ConfigurationOptions {
    fn default() -> Self {
        Self {
            path_separator: '.',
            copy_defaults: false,
        }
    }
}
pub type MemoryConfigurationOptions = ConfigurationOptions;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvalidConfigurationException(pub String);
impl fmt::Display for InvalidConfigurationException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for InvalidConfigurationException {}

fn invalid_section() -> InvalidConfigurationException {
    InvalidConfigurationException("Cannot descend into configuration section".into())
}

fn parts(path: &str, separator: char) -> Result<Vec<&str>, InvalidConfigurationException> {
    if path.is_empty() {
        return Ok(Vec::new());
    }
    let path: Vec<_> = path.split(separator).collect();
    if path.len() > 512 || path.iter().any(|part| part.is_empty()) {
        return Err(InvalidConfigurationException(
            "Invalid or excessively nested configuration path".into(),
        ));
    }
    Ok(path)
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryConfiguration {
    root: MemorySection,
    defaults: Option<Box<Self>>,
    options: ConfigurationOptions,
}
pub trait Configuration: ConfigurationSection {
    fn options(&self) -> &ConfigurationOptions;
    fn options_mut(&mut self) -> &mut ConfigurationOptions;
    fn defaults(&self) -> Option<&MemoryConfiguration>;
    fn set_defaults(&mut self, defaults: MemoryConfiguration);
    fn add_default(
        &mut self,
        path: &str,
        value: Value,
    ) -> Result<(), InvalidConfigurationException>;
}

pub trait ConfigurationSection {
    fn get(&self, path: &str) -> Option<Value>;
    fn get_local(&self, path: &str) -> Option<Value>;
    fn get_default(&self, path: &str) -> Option<Value>;
    fn is_set(&self, path: &str) -> bool;
    fn keys(&self, deep: bool) -> Vec<String>;
    fn values(&self, deep: bool) -> ValueMap;
    fn contains(&self, path: &str, ignore_default: bool) -> bool {
        if ignore_default {
            self.get_local(path).is_some()
        } else {
            self.get(path).is_some()
        }
    }
    fn get_or(&self, path: &str, fallback: Value) -> Value {
        self.get_local(path).unwrap_or(fallback)
    }
    fn string(&self, path: &str) -> Option<String> {
        self.get(path).and_then(|value| value.as_text())
    }
    fn string_or(&self, path: &str, fallback: &str) -> String {
        self.get_local(path)
            .and_then(|value| value.as_text())
            .unwrap_or_else(|| fallback.into())
    }
    fn int(&self, path: &str) -> i32 {
        self.int_or(
            path,
            self.get_default(path)
                .and_then(|value| value.as_i32())
                .unwrap_or_default(),
        )
    }
    fn int_or(&self, path: &str, fallback: i32) -> i32 {
        self.get_local(path)
            .and_then(|value| value.as_i32())
            .unwrap_or(fallback)
    }
    fn long(&self, path: &str) -> i64 {
        self.long_or(
            path,
            self.get_default(path)
                .and_then(|value| value.as_i64())
                .unwrap_or_default(),
        )
    }
    fn long_or(&self, path: &str, fallback: i64) -> i64 {
        self.get_local(path)
            .and_then(|value| value.as_i64())
            .unwrap_or(fallback)
    }
    fn double(&self, path: &str) -> f64 {
        self.double_or(
            path,
            self.get_default(path)
                .and_then(|value| value.as_f64())
                .unwrap_or_default(),
        )
    }
    fn double_or(&self, path: &str, fallback: f64) -> f64 {
        self.get_local(path)
            .and_then(|value| value.as_f64())
            .unwrap_or(fallback)
    }
    fn boolean(&self, path: &str) -> bool {
        self.boolean_or(
            path,
            self.get_default(path)
                .and_then(|value| value.as_bool())
                .unwrap_or_default(),
        )
    }
    fn boolean_or(&self, path: &str, fallback: bool) -> bool {
        self.get_local(path)
            .and_then(|value| value.as_bool())
            .unwrap_or(fallback)
    }
    fn list(&self, path: &str) -> Option<Vec<Value>> {
        let as_list = |value| {
            if let Value::List(items) = value {
                Some(items)
            } else {
                None
            }
        };
        self.get_local(path)
            .and_then(as_list)
            .or_else(|| self.get_default(path).and_then(as_list))
    }
    fn list_or(&self, path: &str, fallback: Vec<Value>) -> Vec<Value> {
        match self.get_local(path) {
            Some(Value::List(value)) => value,
            _ => fallback,
        }
    }
    fn string_list(&self, path: &str) -> Vec<String> {
        self.list(path)
            .unwrap_or_default()
            .iter()
            .filter_map(|value| match value {
                Value::Boolean(_)
                | Value::String(_)
                | Value::Int(_)
                | Value::Long(_)
                | Value::Double(_) => value.as_text(),
                _ => None,
            })
            .collect()
    }
    fn boolean_list(&self, path: &str) -> Vec<bool> {
        self.list(path)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| match value {
                Value::String(v) => v.parse().ok(),
                _ => value.as_bool(),
            })
            .collect()
    }
    fn character_list(&self, path: &str) -> Vec<u16> {
        self.list(path)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| match value {
                Value::String(v) if v.encode_utf16().count() == 1 => v.encode_utf16().next(),
                _ => value.as_i32().map(|value| value as u16),
            })
            .collect()
    }
    fn map_list(&self, path: &str) -> Vec<ValueMap> {
        self.list(path)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| {
                if let Value::Map(map) = value {
                    Some(map)
                } else {
                    None
                }
            })
            .collect()
    }
    fn serializable<T: Clone + 'static>(&self, path: &str) -> Option<T> {
        let decode = |value: Value| value.as_serializable::<T>().cloned();
        self.get_local(path)
            .and_then(decode)
            .or_else(|| self.get_default(path).and_then(decode))
    }
    fn object_or<T: FromConfigurationValue>(&self, path: &str, fallback: T) -> T {
        self.get_local(path)
            .and_then(T::from_value)
            .unwrap_or(fallback)
    }
    fn object<T: FromConfigurationValue>(&self, path: &str) -> Option<T> {
        self.get_local(path)
            .and_then(T::from_value)
            .or_else(|| self.get_default(path).and_then(T::from_value))
    }
    fn integer_list(&self, path: &str) -> Vec<i32> {
        self.list(path)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| match value {
                Value::String(value) => value.parse().ok(),
                _ => value.as_i32(),
            })
            .collect()
    }
    fn long_list(&self, path: &str) -> Vec<i64> {
        self.list(path)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| match value {
                Value::String(value) => value.parse().ok(),
                _ => value.as_i64(),
            })
            .collect()
    }
    fn double_list(&self, path: &str) -> Vec<f64> {
        self.list(path)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| match value {
                Value::String(value) => value.parse().ok(),
                _ => value.as_f64(),
            })
            .collect()
    }
    fn float_list(&self, path: &str) -> Vec<f32> {
        self.list(path)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| match value {
                Value::String(value) => value.parse().ok(),
                _ => value.as_f64().map(|value| value as f32),
            })
            .collect()
    }
    fn short_list(&self, path: &str) -> Vec<i16> {
        self.list(path)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| match value {
                Value::String(value) => value.parse().ok(),
                _ => value.as_i32().map(|value| value as i16),
            })
            .collect()
    }
    fn byte_list(&self, path: &str) -> Vec<i8> {
        self.list(path)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|value| match value {
                Value::String(value) => value.parse().ok(),
                _ => value.as_i32().map(|value| value as i8),
            })
            .collect()
    }
    fn is_string(&self, path: &str) -> bool {
        matches!(self.get(path), Some(Value::String(_)))
    }
    fn is_int(&self, path: &str) -> bool {
        matches!(self.get(path), Some(Value::Int(_)))
    }
    fn is_long(&self, path: &str) -> bool {
        matches!(self.get(path), Some(Value::Long(_)))
    }
    fn is_double(&self, path: &str) -> bool {
        matches!(self.get(path), Some(Value::Double(_)))
    }
    fn is_boolean(&self, path: &str) -> bool {
        matches!(self.get(path), Some(Value::Boolean(_)))
    }
    fn is_list(&self, path: &str) -> bool {
        matches!(self.get(path), Some(Value::List(_)))
    }
    fn is_configuration_section(&self, path: &str) -> bool {
        matches!(self.get(path), Some(Value::Section(_)))
    }
}

pub trait FromConfigurationValue: Sized {
    fn from_value(value: Value) -> Option<Self>;
}
macro_rules! exact_value {
    ($($ty:ty => $variant:ident),+ $(,)?) => {$(
        impl FromConfigurationValue for $ty {
            fn from_value(value: Value) -> Option<Self> {
                if let Value::$variant(value) = value { Some(value) } else { None }
            }
        }
    )+};
}
exact_value!(i32 => Int, i64 => Long, f64 => Double, bool => Boolean, String => String, Vec<Value> => List, ValueMap => Map, MemorySection => Section, SerializedValue => Serialized);

impl MemoryConfiguration {
    pub fn new(defaults: Option<Self>) -> Self {
        Self {
            defaults: defaults.map(Box::new),
            ..Self::default()
        }
    }
    pub fn root(&self) -> &MemorySection {
        &self.root
    }
    fn path<'a>(&self, path: &'a str) -> Result<Vec<&'a str>, InvalidConfigurationException> {
        parts(path, self.options.path_separator)
    }
    fn at(&self, path: &str) -> Option<&SectionPathData> {
        let parts = self.path(path).ok()?;
        let (key, parents) = parts.split_last()?;
        self.root.descend(parents)?.entry(key)
    }
    fn at_mut(&mut self, path: &str) -> Option<&mut SectionPathData> {
        let parts = self.path(path).ok()?;
        let (key, parents) = parts.split_last()?;
        self.root.descend_mut(parents)?.entry_mut(key)
    }
    pub fn set(&mut self, path: &str, value: Value) -> Result<(), InvalidConfigurationException> {
        let parts = self.path(path)?;
        let (key, parents) = parts
            .split_last()
            .ok_or_else(|| InvalidConfigurationException("Cannot set an empty path".into()))?;
        if value == Value::Null {
            if self.root.descend(parents).is_none() && self.defaults.is_some() {
                // Bukkit materializes intermediate sections backed by defaults, even on removal.
                for depth in 1..=parents.len() {
                    let prefix = &parents[..depth];
                    if self.root.descend(prefix).is_some() {
                        continue;
                    }
                    let default_path = prefix.join(&self.options.path_separator.to_string());
                    if !matches!(self.get(&default_path), Some(Value::Section(_))) {
                        return Ok(());
                    }
                    self.root.ensure(prefix).ok_or_else(invalid_section)?;
                }
            }
            if let Some(section) = self.root.descend_mut(parents) {
                section.entries.retain(|(name, _)| name != key);
            }
        } else {
            self.root
                .ensure(parents)
                .ok_or_else(invalid_section)?
                .put(key, value, true);
        }
        Ok(())
    }
    pub fn create_section(
        &mut self,
        path: &str,
    ) -> Result<SectionMut<'_>, InvalidConfigurationException> {
        let parts = self.path(path)?;
        let (key, parents) = parts.split_last().ok_or_else(|| {
            InvalidConfigurationException("Cannot create a section at an empty path".into())
        })?;
        self.root.ensure(parents).ok_or_else(invalid_section)?.put(
            key,
            Value::Section(MemorySection::default()),
            false,
        );
        Ok(SectionMut {
            config: self,
            path: path.into(),
        })
    }
    pub fn create_section_from_map(
        &mut self,
        path: &str,
        values: ValueMap,
    ) -> Result<SectionMut<'_>, InvalidConfigurationException> {
        let separator = self.options.path_separator;
        let mut staged = MemoryConfiguration::default();
        staged.options.path_separator = separator;
        let mut pending = vec![(String::new(), values)];
        while let Some((prefix, values)) = pending.pop() {
            for (key, value) in values {
                let child = create_path(&prefix, &key, separator);
                match value {
                    Value::Map(map) => {
                        staged.create_section(&child)?;
                        pending.push((child, map));
                    }
                    value => staged.set(&child, value)?,
                }
            }
        }
        self.create_section(path)?;
        self.set(path, Value::Section(staged.root))?;
        Ok(SectionMut {
            config: self,
            path: path.into(),
        })
    }
    /// Materializes an empty local section when the same path is a default section.
    pub fn section(&mut self, path: &str) -> Option<SectionMut<'_>> {
        match self.get_local(path) {
            Some(Value::Section(_)) => {}
            None if matches!(self.get_default(path), Some(Value::Section(_))) => {
                return self.create_section(path).ok();
            }
            _ => return None,
        }
        Some(SectionMut {
            config: self,
            path: path.into(),
        })
    }
    pub fn section_ref(&self, path: &str) -> Option<SectionRef<'_>> {
        matches!(self.get(path), Some(Value::Section(_))).then(|| SectionRef {
            config: self,
            path: path.into(),
        })
    }
    pub fn add_defaults(&mut self, values: ValueMap) -> Result<(), InvalidConfigurationException> {
        for (path, value) in values {
            self.add_default(&path, value)?;
        }
        Ok(())
    }
    pub fn add_defaults_from(&mut self, other: &Self) -> Result<(), InvalidConfigurationException> {
        self.add_defaults(
            other
                .values(true)
                .into_iter()
                .filter(|(_, value)| !matches!(value, Value::Section(_)))
                .collect(),
        )
    }
    pub fn comments(&self, path: &str) -> &[Option<String>] {
        self.at(path).map_or(&[], |entry| &entry.comments)
    }
    pub fn inline_comments(&self, path: &str) -> &[Option<String>] {
        self.at(path).map_or(&[], |entry| &entry.inline_comments)
    }
    pub fn set_comments(&mut self, path: &str, comments: Comments) {
        if let Some(entry) = self.at_mut(path) {
            entry.comments = comments;
        }
    }
    pub fn set_inline_comments(&mut self, path: &str, comments: Comments) {
        if let Some(entry) = self.at_mut(path) {
            entry.inline_comments = comments;
        }
    }
    fn local_section(&self, path: &str) -> Option<&MemorySection> {
        self.root.descend(&self.path(path).ok()?)
    }
    fn enumerate(&self, path: &str, deep: bool, reorder: bool) -> ValueMap {
        let mut result = if self.options.copy_defaults {
            self.defaults
                .as_ref()
                .filter(|defaults| defaults.is_configuration_section(path))
                .map_or_else(Vec::new, |defaults| defaults.enumerate(path, deep, reorder))
        } else {
            Vec::new()
        };
        let Some(section) = self.local_section(path) else {
            return result;
        };
        let mut stack: Vec<_> = section
            .entries
            .iter()
            .rev()
            .map(|(key, entry)| (key.clone(), entry))
            .collect();
        while let Some((key, entry)) = stack.pop() {
            if deep && let Value::Section(child) = &entry.value {
                stack.extend(child.entries.iter().rev().map(|(name, data)| {
                    (create_path(&key, name, self.options.path_separator), data)
                }));
            }
            if let Some(index) = result.iter().position(|(existing, _)| *existing == key) {
                if reorder {
                    result.remove(index);
                } else {
                    continue;
                }
            }
            result.push((key, entry.value.clone()));
        }
        result
    }
}

impl ConfigurationSection for MemoryConfiguration {
    fn get(&self, path: &str) -> Option<Value> {
        self.get_local(path).or_else(|| self.get_default(path))
    }
    fn get_local(&self, path: &str) -> Option<Value> {
        if path.is_empty() {
            Some(Value::Section(self.root.clone()))
        } else {
            Some(self.at(path)?.value.clone())
        }
    }
    fn get_default(&self, path: &str) -> Option<Value> {
        self.defaults.as_ref()?.get(path)
    }
    fn is_set(&self, path: &str) -> bool {
        self.contains(path, !self.options.copy_defaults)
    }
    fn keys(&self, deep: bool) -> Vec<String> {
        self.enumerate("", deep, false)
            .into_iter()
            .map(|(key, _)| key)
            .collect()
    }
    fn values(&self, deep: bool) -> ValueMap {
        self.enumerate("", deep, true)
    }
}
impl Configuration for MemoryConfiguration {
    fn options(&self) -> &ConfigurationOptions {
        &self.options
    }
    fn options_mut(&mut self) -> &mut ConfigurationOptions {
        &mut self.options
    }
    fn defaults(&self) -> Option<&MemoryConfiguration> {
        self.defaults.as_deref()
    }
    fn set_defaults(&mut self, defaults: MemoryConfiguration) {
        self.defaults = Some(Box::new(defaults));
    }
    fn add_default(
        &mut self,
        path: &str,
        value: Value,
    ) -> Result<(), InvalidConfigurationException> {
        self.defaults
            .get_or_insert_with(Box::default)
            .set(path, value)
    }
}

pub fn create_path(parent: &str, key: &str, separator: char) -> String {
    if parent.is_empty() {
        key.into()
    } else if key.is_empty() {
        parent.into()
    } else {
        format!("{parent}{separator}{key}")
    }
}

pub struct SectionRef<'a> {
    config: &'a MemoryConfiguration,
    path: String,
}
pub struct SectionMut<'a> {
    config: &'a mut MemoryConfiguration,
    path: String,
}
macro_rules! section_view {
    ($view:ident) => {
        impl $view<'_> {
            pub fn current_path(&self) -> &str {
                &self.path
            }
            pub fn name(&self) -> &str {
                self.path
                    .rsplit(self.config.options.path_separator)
                    .next()
                    .unwrap_or_default()
            }
            pub fn root(&self) -> &MemoryConfiguration {
                self.config
            }
            pub fn parent(&self) -> Option<SectionRef<'_>> {
                if self.path.is_empty() {
                    return None;
                }
                let parent = self
                    .path
                    .rsplit_once(self.config.options.path_separator)
                    .map_or("", |(parent, _)| parent);
                self.config.section_ref(parent)
            }
            pub fn default_section(&self) -> Option<SectionRef<'_>> {
                self.config.defaults()?.section_ref(&self.path)
            }
            fn full_path(&self, path: &str) -> String {
                create_path(&self.path, path, self.config.options.path_separator)
            }
            pub fn comments(&self, path: &str) -> &[Option<String>] {
                self.config.comments(&self.full_path(path))
            }
            pub fn inline_comments(&self, path: &str) -> &[Option<String>] {
                self.config.inline_comments(&self.full_path(path))
            }
        }
        impl ConfigurationSection for $view<'_> {
            fn get(&self, path: &str) -> Option<Value> {
                self.config.get(&self.full_path(path))
            }
            fn get_local(&self, path: &str) -> Option<Value> {
                self.config.get_local(&self.full_path(path))
            }
            fn get_default(&self, path: &str) -> Option<Value> {
                self.config.get_default(&self.full_path(path))
            }
            fn is_set(&self, path: &str) -> bool {
                self.config.is_set(&self.full_path(path))
            }
            fn keys(&self, deep: bool) -> Vec<String> {
                self.config
                    .enumerate(&self.path, deep, false)
                    .into_iter()
                    .map(|(key, _)| key)
                    .collect()
            }
            fn values(&self, deep: bool) -> ValueMap {
                self.config.enumerate(&self.path, deep, true)
            }
        }
    };
}
section_view!(SectionRef);
section_view!(SectionMut);
impl SectionMut<'_> {
    pub fn set(&mut self, path: &str, value: Value) -> Result<(), InvalidConfigurationException> {
        if path.is_empty() {
            return Err(InvalidConfigurationException(
                "Cannot set an empty path".into(),
            ));
        }
        self.config.set(&self.full_path(path), value)
    }
    pub fn create_section(
        &mut self,
        path: &str,
    ) -> Result<SectionMut<'_>, InvalidConfigurationException> {
        if path.is_empty() {
            return Err(InvalidConfigurationException(
                "Cannot create a section at an empty path".into(),
            ));
        }
        self.config.create_section(&self.full_path(path))
    }
    pub fn add_default(
        &mut self,
        path: &str,
        value: Value,
    ) -> Result<(), InvalidConfigurationException> {
        self.config.add_default(&self.full_path(path), value)
    }
    pub fn set_comments(&mut self, path: &str, value: Comments) {
        self.config.set_comments(&self.full_path(path), value);
    }
    pub fn set_inline_comments(&mut self, path: &str, value: Comments) {
        self.config
            .set_inline_comments(&self.full_path(path), value);
    }
}

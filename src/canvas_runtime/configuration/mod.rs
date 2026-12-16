//! Configuration field metadata, ordered YAML nodes, comments, and load callbacks.

mod node_diff;
mod provider;
mod style;
pub mod validation;
mod validator;
mod yaml_document;

pub use node_diff::{Change, ChangeType, NodeDiff};
pub use provider::{ConfigurationCodec, ConfigurationProvider, PatchEvent, YamlDocument};
pub use style::{Comment, EnumDescriptor, Style};
pub use validator::{FieldKind, PartDescriptor, Validator, ValidatorError};

use std::collections::{HashMap, HashSet};
use std::fmt::{self, Write};
use std::fs;
use std::io;
use std::path::Path;

pub struct FieldOrderPropertyUtils;

impl FieldOrderPropertyUtils {
    pub fn to_kebab_case(camel: &str) -> String {
        let mut result = String::new();
        let mut previous: Option<char> = None;
        let mut chars = camel.chars().peekable();
        while let Some(ch) = chars.next() {
            // Canvas uses Character methods on single UTF-16 code units.
            if ch.len_utf16() == 1 && ch.is_uppercase() {
                if previous.is_some_and(|prev| {
                    prev.len_utf16() != 1
                        || !prev.is_uppercase()
                        || chars
                            .peek()
                            .is_some_and(|next| next.len_utf16() == 1 && next.is_lowercase())
                }) {
                    result.push('-');
                }
                result.push(ch.to_lowercase().next().unwrap());
            } else {
                result.push(ch);
            }
            previous = Some(ch);
        }
        result
    }

    pub fn to_camel_case(kebab: &str) -> String {
        let mut result = String::new();
        let mut upper = false;
        for ch in kebab.chars() {
            if ch == '-' {
                upper = true;
            } else if upper {
                result.extend(ch.to_uppercase());
                upper = false;
            } else {
                result.push(ch);
            }
        }
        result
    }

    /// Declarations are supplied subclass first, with each class in field order.
    pub fn ordered_properties<'a>(
        hierarchy: &[&[&'a str]],
        properties: &[Property<'a>],
    ) -> Vec<Property<'a>> {
        let mut order = HashMap::new();
        for (index, &name) in hierarchy.iter().flat_map(|class| class.iter()).enumerate() {
            order.entry(name).or_insert(index);
        }
        let mut ordered: Vec<_> = properties
            .iter()
            .copied()
            .filter(|field| !field.is_static && !field.is_final && !is_part_field(field.name))
            .collect();
        ordered.sort_by_key(|field| order.get(field.name).copied().unwrap_or(usize::MAX));
        let mut seen = HashSet::new();
        ordered.retain(|field| seen.insert(Self::to_kebab_case(field.name)));
        ordered
    }

    pub fn get_property<'a>(
        properties: &'a [Property<'a>],
        yaml_name: &str,
    ) -> Option<&'a Property<'a>> {
        let name = Self::to_camel_case(yaml_name);
        properties
            .iter()
            .find(|property| !property.is_static && property.name == name)
    }
}

fn is_part_field(name: &str) -> bool {
    matches!(name, "processor" | "definitionOverrides")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Property<'a> {
    pub name: &'a str,
    pub is_static: bool,
    pub is_final: bool,
    pub undocumented: Option<Undocumented<'a>>,
}

impl<'a> Property<'a> {
    pub const fn field(name: &'a str) -> Self {
        Self {
            name,
            is_static: false,
            is_final: false,
            undocumented: None,
        }
    }

    pub fn yaml_name(&self) -> String {
        FieldOrderPropertyUtils::to_kebab_case(self.name)
    }
}

/// Documentation exemption attached to a configuration type or field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Undocumented<'a>(pub &'a str);

pub trait Resolver<C> {
    fn on_diff_add(&mut self, _fully_qualified_name: &str) {}
    fn on_diff_remove(&mut self, _fully_qualified_name: &str) {}
    fn on_finish_load(&mut self, instance: &C);

    fn resolve(&mut self, instance: C) -> Option<C> {
        self.on_finish_load(&instance);
        Some(instance)
    }
}

impl<C, F: FnMut(&C)> Resolver<C> for F {
    fn on_finish_load(&mut self, instance: &C) {
        self(instance);
    }
}

pub type Validation = Box<dyn Fn(&YamlValue) -> Result<(), String> + Send + Sync>;
type Processor = Box<dyn Fn(&str, &mut OptionDefinition) + Send + Sync>;

#[derive(Default)]
pub struct OptionDefinition {
    pub style: Option<Style>,
    pub validations: Vec<Validation>,
}

impl OptionDefinition {
    pub fn docs(&mut self, style: Style) -> &mut Self {
        if let Some(existing) = &mut self.style {
            existing.append(style);
        } else {
            self.style = Some(style);
        }
        self
    }

    pub fn comment_style(&self) -> Option<&Style> {
        self.style.as_ref()
    }

    pub fn docs_text(&mut self, parts: &[&str]) -> &mut Self {
        self.docs(Style::wrap(parts))
    }

    pub fn validation(
        &mut self,
        validation: impl Fn(&YamlValue) -> Result<(), String> + Send + Sync + 'static,
    ) -> &mut Self {
        self.validations.push(Box::new(validation));
        self
    }

    pub fn number(&mut self, comparison: validation::NumberComparison) -> &mut Self {
        self.validation(move |value| comparison.validate(value))
    }

    pub fn string(&mut self, kind: validation::StringValidation) -> &mut Self {
        self.validation(move |value| kind.validate(value))
    }

    pub fn greater_than(&mut self, bound: f32) -> &mut Self {
        self.number(validation::NumberComparison::GreaterThan(bound))
    }

    pub fn greater_than_or_equal_to(&mut self, bound: f32) -> &mut Self {
        self.number(validation::NumberComparison::GreaterThanOrEqual(bound))
    }

    pub fn less_than(&mut self, bound: f32) -> &mut Self {
        self.number(validation::NumberComparison::LessThan(bound))
    }

    pub fn less_than_or_equal_to(&mut self, bound: f32) -> &mut Self {
        self.number(validation::NumberComparison::LessThanOrEqual(bound))
    }

    pub fn equals(&mut self, bound: f32) -> &mut Self {
        self.number(validation::NumberComparison::Equal(bound))
    }

    pub fn between(&mut self, min: f32, max: f32) -> &mut Self {
        self.number(validation::NumberComparison::Between(min, max))
    }

    pub fn greedy_string(&mut self) -> &mut Self {
        self.string(validation::StringValidation::GreedyPhrase)
    }

    pub fn identifier(&mut self) -> &mut Self {
        self.string(validation::StringValidation::Identifier)
    }

    pub fn word(&mut self) -> &mut Self {
        self.string(validation::StringValidation::SingleWord)
    }

    pub fn validate(&self, value: &YamlValue) -> Result<(), String> {
        self.validations
            .iter()
            .try_for_each(|validate| validate(value))
    }
}

pub struct Part<'a> {
    declared: &'a [Property<'a>],
    pub undocumented: Option<Undocumented<'a>>,
    processor: Option<Processor>,
    overrides: HashMap<String, OptionDefinition>,
}

impl<'a> Part<'a> {
    pub fn new(declared: &'a [Property<'a>]) -> Self {
        Self {
            declared,
            undocumented: None,
            processor: None,
            overrides: HashMap::new(),
        }
    }

    pub fn stream(
        &mut self,
        processor: impl Fn(&str, &mut OptionDefinition) + Send + Sync + 'static,
    ) -> Result<(), &'static str> {
        if self.processor.is_some() {
            return Err("Value already set");
        }
        self.processor = Some(Box::new(processor));
        Ok(())
    }

    pub fn option(&mut self, target: &str) -> Result<&mut OptionDefinition, String> {
        if !self.declared.iter().any(|field| field.name == target) {
            return Err(format!("Target '{target}' doesn't exist"));
        }
        let definition = self.overrides.entry(target.to_owned()).or_default();
        *definition = OptionDefinition::default();
        Ok(definition)
    }

    pub fn declared_fields(&self) -> &'a [Property<'a>] {
        self.declared
    }

    pub fn documentation_exemption(&self, field: &Property<'a>) -> Option<Undocumented<'a>> {
        field.undocumented.or(self.undocumented)
    }

    pub fn documentation_issues(&self, class_name: &str) -> Vec<String> {
        self.declared
            .iter()
            .filter(|field| !field.is_static)
            .filter_map(|field| self.documentation_issue(class_name, field))
            .collect()
    }

    fn documentation_issue(&self, class_name: &str, field: &Property<'a>) -> Option<String> {
        let name = field.name;
        if let Some(Undocumented(reason)) = self.documentation_exemption(field) {
            return reason.chars().all(validation::java_whitespace).then(|| format!(
                "{class_name}.{name} is annotated with @Undocumented but has an empty \"because\" field"
            ));
        }
        match self.overrides.get(name) {
            None => Some(format!(
                "{class_name}.{name} is missing the required option(\"{name}\") definition"
            )),
            Some(definition) if definition.style.is_none() => Some(format!(
                "{class_name}.{name} is missing the required docs(...) documentation definition"
            )),
            Some(_) => None,
        }
    }

    pub fn harvest(mut self) -> HashMap<String, OptionDefinition> {
        for field in self.declared {
            let definition = self.overrides.entry(field.name.to_owned()).or_default();
            if let Some(processor) = &self.processor {
                processor(field.name, definition);
            }
        }
        self.overrides
    }

    /// Updates existing values using the caller's YAML composer to retain file nodes and comments.
    pub fn save(
        path: &Path,
        current: &YamlMapping,
        compose: impl FnOnce(&str) -> io::Result<YamlMapping>,
    ) -> io::Result<()> {
        Self::save_document(path, &YamlValue::Mapping(current.clone()), |source| {
            if source.trim().is_empty() {
                return Ok(None);
            }
            compose(source).map(|mapping| Some(YamlDocument::new(YamlValue::Mapping(mapping))))
        })
    }

    pub fn save_document(
        path: &Path,
        current: &YamlValue,
        compose: impl FnOnce(&str) -> io::Result<Option<YamlDocument>>,
    ) -> io::Result<()> {
        provider::ensure_parent(path)?;
        if !path.try_exists()? {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Unable to save because save target doesn't exist. Deleted?",
            ));
        }
        let mut file = compose(&fs::read_to_string(path)?)?.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "Composed file cannot be null. Did someone empty the config contents?",
            )
        })?;
        if let (YamlValue::Mapping(file), YamlValue::Mapping(current)) = (&mut file.root, current) {
            file.merge(current);
        }
        ConfigurationProvider::write(path, &file, true, &[])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Token {
    pub name: String,
    pub children: Vec<Token>,
    pub style: Option<Style>,
}

impl Token {
    pub fn build_tree(part: Part<'_>, nested: &mut HashMap<String, Vec<Token>>) -> Vec<Self> {
        let declared = part.declared;
        let mut definitions = part.harvest();
        declared
            .iter()
            .filter(|field| !field.is_final)
            .map(|field| Self {
                name: field.name.to_owned(),
                children: nested.remove(field.name).unwrap_or_default(),
                style: definitions
                    .remove(field.name)
                    .and_then(|definition| definition.style),
            })
            .collect()
    }

    /// Finds the parent by identity in the tree that owns this token.
    pub fn parent_in<'a>(&self, roots: &'a [Self]) -> Option<&'a Self> {
        for root in roots {
            if root.children.iter().any(|child| std::ptr::eq(self, child)) {
                return Some(root);
            }
            if let Some(parent) = self.parent_in(&root.children) {
                return Some(parent);
            }
        }
        None
    }

    /// A YAML block comment's value, excluding the leading comment marker.
    pub fn to_comment_line(text: &str) -> String {
        if text.is_empty() {
            String::new()
        } else {
            format!(" {text}")
        }
    }

    pub fn compile_style(style: &Style, limit: impl TryInto<usize>) -> Vec<String> {
        style
            .compile(limit)
            .iter()
            .map(|line| Self::to_comment_line(line))
            .collect()
    }

    pub fn build_comment_lines(raw: &str, limit: impl TryInto<usize>) -> Vec<String> {
        Self::compile_style(&Style::wrap(&[raw]), limit)
    }

    pub fn inject_node_comments(
        tokens: &[Self],
        node: &mut YamlValue,
        limit: impl TryInto<usize>,
    ) -> Result<(), &'static str> {
        let YamlValue::Mapping(mapping) = node else {
            return Err("Nodes that are not instanceof MappingNode are not supported");
        };
        Self::inject_comments(tokens, mapping, limit);
        Ok(())
    }

    pub fn inject_comments(tokens: &[Self], mapping: &mut YamlMapping, limit: impl TryInto<usize>) {
        let limit = limit.try_into().unwrap_or(0);
        let token_by_key: HashMap<_, _> = tokens
            .iter()
            .map(|token| (FieldOrderPropertyUtils::to_kebab_case(&token.name), token))
            .collect();
        for entry in &mut mapping.0 {
            if let Some(token) = entry.scalar_key().and_then(|key| token_by_key.get(key)) {
                if let Some(style) = &token.style {
                    entry.comments = style.compile(limit);
                }
                if !token.children.is_empty()
                    && let YamlValue::Mapping(nested) = &mut entry.value
                {
                    Self::inject_comments(&token.children, nested, limit);
                }
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum YamlValue {
    Null,
    Bool(bool),
    Integer(i64),
    Float(f64),
    String(String),
    Sequence(Vec<Self>),
    Mapping(YamlMapping),
}

#[derive(Clone, Debug, PartialEq)]
pub struct YamlEntry {
    pub key: String,
    pub value: YamlValue,
    pub comments: Vec<String>,
    pub inline_comment: Option<String>,
    complex_key: Option<Box<YamlValue>>,
}

impl YamlEntry {
    pub fn new(key: impl Into<String>, value: YamlValue) -> Self {
        Self {
            key: key.into(),
            value,
            comments: Vec::new(),
            inline_comment: None,
            complex_key: None,
        }
    }

    pub fn with_complex_key(key: YamlValue, value: YamlValue) -> Result<Self, &'static str> {
        if !matches!(key, YamlValue::Mapping(_) | YamlValue::Sequence(_)) {
            return Err("Complex keys must be mapping or sequence nodes");
        }
        Ok(Self {
            key: String::new(),
            value,
            comments: Vec::new(),
            inline_comment: None,
            complex_key: Some(Box::new(key)),
        })
    }

    pub fn scalar_key(&self) -> Option<&str> {
        self.complex_key.is_none().then_some(&self.key)
    }

    pub fn complex_key(&self) -> Option<&YamlValue> {
        self.complex_key.as_deref()
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct YamlMapping(pub Vec<YamlEntry>);

impl YamlMapping {
    pub fn represent(properties: &[Property<'_>], mut read: impl FnMut(&str) -> YamlValue) -> Self {
        Self(
            properties
                .iter()
                .map(|property| YamlEntry::new(property.yaml_name(), read(property.name)))
                .collect(),
        )
    }

    pub fn merge(&mut self, patch: &Self) {
        self.merge_with(patch, "", &mut |_, _| {});
    }

    fn merge_with(
        &mut self,
        patch: &Self,
        prefix: &str,
        report: &mut impl FnMut(PatchEvent, &str),
    ) {
        for (_, new) in node_diff::index_by_key(patch) {
            let name = if prefix.is_empty() {
                new.key.clone()
            } else {
                format!("{prefix}.{}", new.key)
            };
            let Some(entry) = self
                .0
                .iter_mut()
                .rfind(|entry| entry.scalar_key() == Some(new.key.as_str()))
            else {
                report(PatchEvent::UnknownKey, &name);
                continue;
            };
            if let (YamlValue::Mapping(base), YamlValue::Mapping(patch)) =
                (&mut entry.value, &new.value)
            {
                base.merge_with(patch, &name, report);
            } else {
                for entry in self
                    .0
                    .iter_mut()
                    .filter(|entry| entry.scalar_key() == Some(new.key.as_str()))
                {
                    entry.value = new.value.clone();
                }
                report(PatchEvent::Override, &name);
            }
        }
    }

    /// Keeps existing key positions and comments, and appends additions in schema order.
    pub fn reload(
        file: Option<Self>,
        defaults: Self,
        tokens: &[Token],
        limit: usize,
        resolver: &mut impl Resolver<Self>,
    ) -> Self {
        let result = Self::prepare_reload(file, defaults, tokens, limit, resolver);
        resolver.on_finish_load(&result);
        result
    }

    /// Resolves the final mapping into a typed config before invoking the finish callback.
    pub fn reload_with<C, E>(
        file: Option<Self>,
        defaults: Self,
        tokens: &[Token],
        limit: usize,
        resolver: &mut impl Resolver<C>,
        decode: impl FnOnce(Self) -> Result<C, E>,
    ) -> Result<C, E> {
        let result = decode(Self::prepare_reload(
            file, defaults, tokens, limit, resolver,
        ))?;
        resolver.on_finish_load(&result);
        Ok(result)
    }

    fn prepare_reload<C>(
        file: Option<Self>,
        mut defaults: Self,
        tokens: &[Token],
        limit: usize,
        resolver: &mut impl Resolver<C>,
    ) -> Self {
        if let Some(mut file) = file {
            let mut diff = NodeDiff::between(&mut file, &defaults, tokens, limit);
            diff.apply_with(|kind, name| match kind {
                ChangeType::Add => resolver.on_diff_add(name),
                ChangeType::Remove => resolver.on_diff_remove(name),
            })
            .expect("computed diff has a tuple for every addition");
            file
        } else {
            Token::inject_comments(tokens, &mut defaults, limit);
            defaults
        }
    }

    pub fn to_yaml(&self) -> String {
        let mut result = String::new();
        if self.0.is_empty() {
            result.push_str("{}\n");
        } else {
            self.write_entries(0, &mut result)
                .expect("writing to String");
        }
        result
    }

    fn write_entries(&self, indent: usize, out: &mut String) -> fmt::Result {
        for entry in &self.0 {
            write_comments(&entry.comments, indent, out)?;
            write!(out, "{:indent$}", "")?;
            entry.write(indent, out)?;
        }
        Ok(())
    }
}

impl YamlEntry {
    fn write(&self, indent: usize, out: &mut String) -> fmt::Result {
        if let Some(comment) = &self.inline_comment {
            let mut rendered = String::new();
            self.write_body(indent, &mut rendered)?;
            let first_line = rendered.find('\n').unwrap_or(rendered.len());
            rendered.insert_str(first_line, comment);
            return out.write_str(&rendered);
        }
        self.write_body(indent, out)
    }

    fn write_body(&self, indent: usize, out: &mut String) -> fmt::Result {
        if let Some(key) = self.complex_key() {
            out.write_char('?')?;
            key.write_after_prefix(indent, false, out)?;
            write!(out, "{:indent$}:", "")?;
            return self.value.write_after_prefix(indent, false, out);
        }
        if plain_key(&self.key) {
            out.write_str(&self.key)?;
        } else if self.key.chars().all(|ch| {
            !ch.is_control()
                && !matches!(
                    ch,
                    '\u{2028}' | '\u{2029}' | '\u{feff}' | '\u{fffe}' | '\u{ffff}'
                )
        }) {
            out.write_char('\'')?;
            for ch in self.key.chars() {
                out.write_char(ch)?;
                if ch == '\'' {
                    out.write_char(ch)?;
                }
            }
            out.write_char('\'')?;
        } else {
            quote(out, &self.key)?;
        }
        out.write_char(':')?;
        self.value.write_after_prefix(indent, false, out)
    }
}

fn write_comments(comments: &[String], indent: usize, out: &mut String) -> fmt::Result {
    for comment in comments {
        for line in comment.split('\n') {
            writeln!(out, "{:indent$}#{}", "", Token::to_comment_line(line))?;
        }
    }
    Ok(())
}

fn plain_key(key: &str) -> bool {
    (key.starts_with(|ch: char| ch.is_alphabetic() || ch == '_'))
        && !key.ends_with(char::is_whitespace)
        && !key.chars().any(char::is_control)
        && !key.contains([
            ',', '[', ']', '{', '}', '\u{2028}', '\u{2029}', '\u{feff}', '\u{fffe}', '\u{ffff}',
        ])
        && !key.contains(": ")
        && !key.ends_with(':')
        && !key.contains(" #")
        && !matches!(
            key.to_ascii_lowercase().as_str(),
            "null" | "true" | "false" | "yes" | "no" | "on" | "off" | "y" | "n"
        )
}

impl YamlValue {
    fn write_after_prefix(&self, indent: usize, item: bool, out: &mut String) -> fmt::Result {
        match self {
            Self::Mapping(mapping) if !mapping.0.is_empty() => {
                let nested_indent = indent + 3;
                let mut entries = mapping.0.iter();
                if item && mapping.0[0].comments.is_empty() {
                    out.write_str("  ")?;
                    mapping.0[0].write(nested_indent, out)?;
                    entries.next();
                    for entry in entries {
                        write_comments(&entry.comments, nested_indent, out)?;
                        write!(out, "{:nested_indent$}", "")?;
                        entry.write(nested_indent, out)?;
                    }
                    Ok(())
                } else {
                    writeln!(out)?;
                    mapping.write_entries(nested_indent, out)
                }
            }
            Self::Sequence(values) if !values.is_empty() => {
                let nested_indent = if item { indent + 3 } else { indent };
                for (index, value) in values.iter().enumerate() {
                    if item && index == 0 {
                        out.write_str("  -")?;
                    } else {
                        if index == 0 {
                            writeln!(out)?;
                        }
                        write!(out, "{:nested_indent$}-", "")?;
                    }
                    value.write_after_prefix(nested_indent, true, out)?;
                }
                Ok(())
            }
            _ => {
                out.write_char(' ')?;
                match self {
                    Self::Null => out.write_str("null")?,
                    Self::Bool(value) => write!(out, "{value}")?,
                    Self::Integer(value) => write!(out, "{value}")?,
                    Self::Float(value) if value.is_nan() => out.write_str(".NaN")?,
                    Self::Float(value) if *value == f64::INFINITY => out.write_str(".inf")?,
                    Self::Float(value) if *value == f64::NEG_INFINITY => out.write_str("-.inf")?,
                    Self::Float(value) => write!(out, "{value:?}")?,
                    Self::String(value) => quote(out, value)?,
                    Self::Mapping(_) => write!(out, "{{\n{:width$}}}", "", width = indent + 3)?,
                    Self::Sequence(_) => write!(out, "[\n{:width$}]", "", width = indent + 3)?,
                }
                writeln!(out)
            }
        }
    }
}

fn quote(out: &mut String, text: &str) -> fmt::Result {
    out.write_char('"')?;
    for ch in text.chars() {
        match ch {
            '"' => out.write_str("\\\"")?,
            '\\' => out.write_str("\\\\")?,
            '\0' => out.write_str("\\0")?,
            '\u{07}' => out.write_str("\\a")?,
            '\u{08}' => out.write_str("\\b")?,
            '\t' => out.write_str("\\t")?,
            '\n' => out.write_str("\\n")?,
            '\u{0b}' => out.write_str("\\v")?,
            '\u{0c}' => out.write_str("\\f")?,
            '\r' => out.write_str("\\r")?,
            '\u{1b}' => out.write_str("\\e")?,
            '\u{85}' => out.write_str("\\N")?,
            '\u{a0}' => out.write_str("\\_")?,
            '\u{2028}' => out.write_str("\\L")?,
            '\u{2029}' => out.write_str("\\P")?,
            ch if ch.is_control() => write!(out, "\\x{:02X}", u32::from(ch))?,
            '\u{feff}' | '\u{fffe}' | '\u{ffff}' => write!(out, "\\u{:04X}", u32::from(ch))?,
            ch => out.write_char(ch)?,
        }
    }
    out.write_char('"')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Events(Vec<String>);

    impl Resolver<YamlMapping> for Events {
        fn on_diff_add(&mut self, name: &str) {
            self.0.push(format!("+{name}"));
        }
        fn on_diff_remove(&mut self, name: &str) {
            self.0.push(format!("-{name}"));
        }
        fn on_finish_load(&mut self, _: &YamlMapping) {
            self.0.push("finished".into());
        }
    }

    #[test]
    fn field_order_and_yaml_names_follow_canvas_representation() {
        let mut final_field = Property::field("finalField");
        final_field.is_final = true;
        let candidates = [
            Property::field("baseText"),
            Property::field("unknown"),
            final_field,
            Property::field("definitionOverrides"),
            Property::field("httpURL"),
            Property::field("active"),
        ];
        let ordered = FieldOrderPropertyUtils::ordered_properties(
            &[&["active", "httpURL"], &["baseText"]],
            &candidates,
        );
        assert_eq!(
            ordered.iter().map(Property::yaml_name).collect::<Vec<_>>(),
            ["active", "http-url", "base-text", "unknown"]
        );
        assert_eq!(
            FieldOrderPropertyUtils::to_kebab_case("HTTPServer"),
            "http-server"
        );
        assert_eq!(
            FieldOrderPropertyUtils::to_camel_case("http--server-"),
            "httpServer"
        );
        let nodes = YamlMapping::represent(&ordered, |_| YamlValue::String("a\n\"b".into()));
        assert_eq!(
            nodes.to_yaml(),
            "active: \"a\\n\\\"b\"\nhttp-url: \"a\\n\\\"b\"\nbase-text: \"a\\n\\\"b\"\nunknown: \"a\\n\\\"b\"\n"
        );
    }

    #[test]
    fn block_yaml_layout_matches_canvas_serializer() {
        use YamlValue::*;
        let config = YamlMapping(vec![
            YamlEntry::new(
                "nested-part",
                Mapping(YamlMapping(vec![YamlEntry::new("active", Bool(true))])),
            ),
            YamlEntry::new(
                "text-list",
                Sequence(vec![String("a".into()), String("b".into())]),
            ),
            YamlEntry::new("empty-list", Sequence(vec![])),
            YamlEntry::new("local-text", String("line\nb".into())),
            YamlEntry::new(
                "value-map",
                Mapping(YamlMapping(vec![YamlEntry::new("yes", String("v".into()))])),
            ),
        ]);
        assert_eq!(
            config.to_yaml(),
            "nested-part:\n   active: true\ntext-list:\n- \"a\"\n- \"b\"\nempty-list: [\n   ]\nlocal-text: \"line\\nb\"\nvalue-map:\n   'yes': \"v\"\n"
        );
    }

    #[test]
    fn resolver_diff_matches_nested_add_remove_and_appends_new_keys() {
        let file = YamlMapping(vec![
            YamlEntry::new("keep", YamlValue::Integer(8)),
            YamlEntry::new("section", YamlValue::Null),
            YamlEntry::new("old", YamlValue::Null),
        ]);
        let defaults = YamlMapping(vec![
            YamlEntry::new(
                "section",
                YamlValue::Mapping(YamlMapping(vec![YamlEntry::new(
                    "child-name",
                    YamlValue::Bool(true),
                )])),
            ),
            YamlEntry::new("keep", YamlValue::Integer(1)),
        ]);
        let tokens = [Token {
            name: "section".into(),
            style: Some(Style::wrap(&["whole", "section"])),
            children: vec![Token {
                name: "childName".into(),
                style: Some(Style::wrap(&["child docs"])),
                children: vec![],
            }],
        }];
        let mut events = Events::default();
        let result = YamlMapping::reload(Some(file), defaults.clone(), &tokens, 8, &mut events);
        assert_eq!(events.0, ["-section", "+section", "-old", "finished"]);
        assert_eq!(
            result.to_yaml(),
            "keep: 8\n# whole\n# section\nsection:\n   # child\n   # docs\n   child-name: true\n"
        );
        events.0.clear();
        let _ = YamlMapping::reload(None, defaults, &tokens, 8, &mut events);
        assert_eq!(events.0, ["finished"]);
    }
}

#[cfg(test)]
#[path = "../tests.rs"]
mod parity_tests;

//! File-backed configuration and the YAML node representation.

use super::serialization::{ConfigurationSerialization, SERIALIZED_TYPE_KEY};
use super::{
    Comments, ConfigurationSection, InvalidConfigurationException, MemoryConfiguration, Value,
    create_path,
};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de, ser::SerializeMap};
use serde_saphyr::{DuplicateKeyPolicy, Spanned};
use std::fmt;
use std::io::{self, Read};
use std::ops::{Deref, DerefMut};
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct FileConfigurationOptions {
    pub header: Comments,
    pub footer: Comments,
    pub parse_comments: bool,
}
impl Default for FileConfigurationOptions {
    fn default() -> Self {
        Self {
            header: Vec::new(),
            footer: Vec::new(),
            parse_comments: true,
        }
    }
}
impl FileConfigurationOptions {
    pub fn header_text(&self) -> String {
        self.header
            .iter()
            .map(|line| line.as_deref().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n")
    }
    pub fn set_header_text(&mut self, text: Option<&str>) {
        self.header = text.map_or_else(Vec::new, |text| {
            text.split_terminator('\n')
                .map(|line| (!line.is_empty()).then(|| line.into()))
                .collect()
        });
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct YamlConfigurationOptions {
    pub file: FileConfigurationOptions,
    indent: usize,
    pub width: usize,
    pub code_point_limit: usize,
}
impl Default for YamlConfigurationOptions {
    fn default() -> Self {
        Self {
            file: FileConfigurationOptions::default(),
            indent: 2,
            width: 80,
            code_point_limit: i32::MAX as usize,
        }
    }
}
impl YamlConfigurationOptions {
    pub fn indent(&self) -> usize {
        self.indent
    }
    pub fn set_indent(&mut self, indent: usize) -> Result<(), InvalidConfigurationException> {
        if !(2..=9).contains(&indent) {
            return Err(InvalidConfigurationException(
                "YAML indentation must be between 2 and 9".into(),
            ));
        }
        self.indent = indent;
        Ok(())
    }
}

#[derive(Debug)]
pub enum FileConfigurationError {
    Io(io::Error),
    Invalid(InvalidConfigurationException),
}
impl fmt::Display for FileConfigurationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => error.fmt(f),
            Self::Invalid(error) => error.fmt(f),
        }
    }
}
impl std::error::Error for FileConfigurationError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Invalid(error) => Some(error),
        }
    }
}
pub trait FileConfiguration {
    fn save_to_string(&self) -> Result<String, InvalidConfigurationException>;
    fn load_from_string(&mut self, contents: &str) -> Result<(), InvalidConfigurationException>;
    fn save(&self, path: impl AsRef<Path>) -> Result<(), FileConfigurationError> {
        let path = path.as_ref();
        let contents = self
            .save_to_string()
            .map_err(FileConfigurationError::Invalid)?;
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            std::fs::create_dir_all(parent).map_err(FileConfigurationError::Io)?;
        }
        std::fs::write(path, contents).map_err(FileConfigurationError::Io)
    }
    fn load(&mut self, path: impl AsRef<Path>) -> Result<(), FileConfigurationError> {
        let file = std::fs::File::open(path).map_err(FileConfigurationError::Io)?;
        self.load_reader(file)
    }
    fn load_reader(&mut self, mut reader: impl Read) -> Result<(), FileConfigurationError> {
        let mut contents = String::new();
        reader
            .read_to_string(&mut contents)
            .map_err(FileConfigurationError::Io)?;
        self.load_from_string(&contents)
            .map_err(FileConfigurationError::Invalid)
    }
}

pub struct YamlConfiguration {
    config: MemoryConfiguration,
    pub yaml_options: YamlConfigurationOptions,
    pub serialization: ConfigurationSerialization,
}
impl Default for YamlConfiguration {
    fn default() -> Self {
        Self {
            config: MemoryConfiguration::default(),
            yaml_options: YamlConfigurationOptions::default(),
            serialization: ConfigurationSerialization::with_bukkit_types(),
        }
    }
}
impl Deref for YamlConfiguration {
    type Target = MemoryConfiguration;
    fn deref(&self) -> &Self::Target {
        &self.config
    }
}
impl DerefMut for YamlConfiguration {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.config
    }
}
impl YamlConfiguration {
    pub fn load_configuration(reader: impl Read) -> Result<Self, FileConfigurationError> {
        let mut configuration = Self::default();
        configuration.load_reader(reader)?;
        Ok(configuration)
    }
    pub fn load_configuration_file(path: impl AsRef<Path>) -> Result<Self, FileConfigurationError> {
        let mut configuration = Self::default();
        match configuration.load(path) {
            Ok(()) => Ok(configuration),
            Err(FileConfigurationError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
                Ok(configuration)
            }
            Err(error) => Err(error),
        }
    }
}

#[derive(Debug)]
enum YamlNode {
    Scalar(Value),
    Sequence(Vec<YamlNode>),
    Mapping(Vec<(Spanned<YamlNode>, YamlNode)>),
}
impl<'de> Deserialize<'de> for YamlNode {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct NodeVisitor;
        impl<'de> de::Visitor<'de> for NodeVisitor {
            type Value = YamlNode;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a YAML value")
            }
            fn visit_unit<E: de::Error>(self) -> Result<YamlNode, E> {
                Ok(YamlNode::Scalar(Value::Null))
            }
            fn visit_bool<E: de::Error>(self, value: bool) -> Result<YamlNode, E> {
                Ok(YamlNode::Scalar(value.into()))
            }
            fn visit_i64<E: de::Error>(self, value: i64) -> Result<YamlNode, E> {
                Ok(YamlNode::Scalar(
                    i32::try_from(value).map_or(Value::Long(value), Value::Int),
                ))
            }
            fn visit_u64<E: de::Error>(self, value: u64) -> Result<YamlNode, E> {
                if let Ok(value) = i64::try_from(value) {
                    self.visit_i64(value)
                } else {
                    Ok(YamlNode::Scalar(value.to_string().into()))
                }
            }
            fn visit_f64<E: de::Error>(self, value: f64) -> Result<YamlNode, E> {
                Ok(YamlNode::Scalar(value.into()))
            }
            fn visit_str<E: de::Error>(self, value: &str) -> Result<YamlNode, E> {
                Ok(YamlNode::Scalar(value.into()))
            }
            fn visit_seq<A: de::SeqAccess<'de>>(
                self,
                mut sequence: A,
            ) -> Result<YamlNode, A::Error> {
                let mut values = Vec::new();
                while let Some(value) = sequence.next_element()? {
                    values.push(value);
                }
                Ok(YamlNode::Sequence(values))
            }
            fn visit_map<A: de::MapAccess<'de>>(
                self,
                mut mapping: A,
            ) -> Result<YamlNode, A::Error> {
                let mut values = Vec::new();
                while let Some(value) = mapping.next_entry()? {
                    values.push(value);
                }
                Ok(YamlNode::Mapping(values))
            }
        }
        deserializer.deserialize_any(NodeVisitor)
    }
}
fn yaml_key(node: &YamlNode) -> Result<String, InvalidConfigurationException> {
    if let YamlNode::Scalar(value) = node {
        Ok(value.as_text().unwrap_or_else(|| "null".into()))
    } else {
        Err(InvalidConfigurationException(
            "Unsupported collection used as a configuration key".into(),
        ))
    }
}

pub struct YamlConstructor<'a>(pub &'a ConfigurationSerialization);
impl YamlConstructor<'_> {
    fn construct(&self, node: YamlNode) -> Result<Value, InvalidConfigurationException> {
        match node {
            YamlNode::Scalar(value) => Ok(value),
            YamlNode::Sequence(nodes) => nodes
                .into_iter()
                .map(|node| self.construct(node))
                .collect::<Result<_, _>>()
                .map(Value::List),
            YamlNode::Mapping(nodes) => {
                let values = nodes
                    .into_iter()
                    .map(|(key, node)| Ok((yaml_key(&key.value)?, self.construct(node)?)))
                    .collect::<Result<Vec<_>, _>>()?;
                if values.iter().any(|(key, _)| key == SERIALIZED_TYPE_KEY) {
                    Ok(self.0.deserialize(&values)?.into())
                } else {
                    Ok(Value::Map(values))
                }
            }
        }
    }
    fn load_section(
        &self,
        config: &mut MemoryConfiguration,
        parent: &str,
        nodes: Vec<(Spanned<YamlNode>, YamlNode)>,
        source: &[&str],
    ) -> Result<(), InvalidConfigurationException> {
        for (key, node) in nodes {
            let name = yaml_key(&key.value)?;
            if name.is_empty() {
                return Err(InvalidConfigurationException(
                    "Empty YAML configuration key".into(),
                ));
            }
            let path = create_path(parent, &name, config.options.path_separator);
            match node {
                YamlNode::Mapping(nodes) if !nodes.iter().any(|(key, _)| {
                    matches!(&key.value, YamlNode::Scalar(Value::String(key)) if key == SERIALIZED_TYPE_KEY)
                }) => {
                    config.create_section(&path)?;
                    self.load_section(config, &path, nodes, source)?;
                }
                value => config.set(&path, self.construct(value)?)?,
            }
            if let Some(index) = (key.referenced.line() as usize).checked_sub(1)
                && let Some(line) = source.get(index)
            {
                let column = (key.referenced.column() as usize).saturating_sub(1);
                let key_at_line_start = line.chars().take(column).all(char::is_whitespace);
                if key_at_line_start {
                    let first = index
                        == source
                            .iter()
                            .position(|line| is_content(line))
                            .unwrap_or(usize::MAX);
                    let mut comments = preceding_comments(source, index);
                    if first && let Some(last_blank) = comments.iter().rposition(Option::is_none) {
                        comments.drain(..=last_blank);
                    }
                    config.set_comments(&path, comments);
                    if let Some(comment) = inline_comment(line) {
                        config.set_inline_comments(&path, vec![Some(comment.into())]);
                    }
                }
            }
        }
        Ok(())
    }
}

/// YAML representation of a value, including Bukkit's serialization marker.
pub struct YamlRepresenter<'a>(pub &'a Value);
impl Serialize for YamlRepresenter<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            Value::Null => serializer.serialize_unit(),
            Value::Boolean(value) => serializer.serialize_bool(*value),
            Value::Int(value) => serializer.serialize_i32(*value),
            Value::Long(value) => serializer.serialize_i64(*value),
            Value::Double(value) => serializer.serialize_f64(*value),
            Value::String(value) => serializer.serialize_str(value),
            Value::List(items) => serializer.collect_seq(items.iter().map(YamlRepresenter)),
            Value::Map(items) => serializer.collect_map(
                items
                    .iter()
                    .map(|(key, value)| (key, YamlRepresenter(value))),
            ),
            Value::Section(section) => serializer.collect_map(
                section
                    .entries()
                    .map(|(key, data)| (key, YamlRepresenter(&data.value))),
            ),
            Value::Serialized(value) => {
                let mut map = serializer.serialize_map(None)?;
                for (key, value) in value.tagged_map() {
                    map.serialize_entry(&key, &YamlRepresenter(&value))?;
                }
                map.end()
            }
        }
    }
}

fn comment_text(line: &str) -> Option<Option<String>> {
    let line = line.trim_start();
    if line.is_empty() {
        return Some(None);
    }
    line.strip_prefix('#')
        .map(|text| Some(text.strip_prefix(' ').unwrap_or(text).into()))
}
fn is_content(line: &str) -> bool {
    comment_text(line).is_none()
}
fn preceding_comments(lines: &[&str], index: usize) -> Comments {
    let mut comments: Comments = lines[..index]
        .iter()
        .rev()
        .map_while(|line| comment_text(line))
        .collect();
    comments.reverse();
    comments
}
fn inline_comment(line: &str) -> Option<&str> {
    let mut quote = None;
    let mut escaped = false;
    let mut previous = None;
    let mut after_colon = false;
    for (index, character) in line.char_indices() {
        if escaped {
            escaped = false;
        } else if let Some(delimiter) = quote {
            if delimiter == '"' && character == '\\' {
                escaped = true;
            } else if delimiter == character {
                quote = None;
            }
        } else {
            match character {
                '\'' | '"'
                    if previous.is_none_or(|c: char| c.is_whitespace() || ":[{,".contains(c)) =>
                {
                    quote = Some(character)
                }
                ':' => after_colon = true,
                '#' if after_colon && previous.is_some_and(char::is_whitespace) => {
                    let text = &line[index + 1..];
                    return Some(text.strip_prefix(' ').unwrap_or(text));
                }
                _ => {}
            }
        }
        previous = Some(character);
    }
    None
}
fn emit_comments(output: &mut String, indent: usize, comments: &[Option<String>]) {
    for comment in comments {
        if let Some(text) = comment {
            output.push_str(&" ".repeat(indent));
            output.push('#');
            if !text.is_empty() {
                output.push(' ');
                output.push_str(text);
            }
        }
        output.push('\n');
    }
}
fn emit_section(
    config: &MemoryConfiguration,
    options: &YamlConfigurationOptions,
    path: &str,
    indent: usize,
    output: &mut String,
) -> Result<(), InvalidConfigurationException> {
    let values = if path.is_empty() {
        config.values(false)
    } else if let Some(section) = config.section_ref(path) {
        section.values(false)
    } else {
        Vec::new()
    };
    for (key, value) in values {
        let full_path = create_path(path, &key, config.options.path_separator);
        if options.file.parse_comments {
            emit_comments(output, indent, config.comments(&full_path));
        }
        let inline = if options.file.parse_comments {
            config.inline_comments(&full_path)
        } else {
            &[]
        };
        let is_section = matches!(value, Value::Section(_))
            && config
                .section_ref(&full_path)
                .is_some_and(|section| !section.keys(false).is_empty());
        let serialized = Value::Map(vec![(key, if is_section { Value::Null } else { value })]);
        let mut serializer_options = serde_saphyr::SerializerOptions::default();
        serializer_options.indent_step = options.indent;
        serializer_options.folded_wrap_chars = options.width.max(1);
        let yaml =
            serde_saphyr::to_string_with_options(&YamlRepresenter(&serialized), serializer_options)
                .map_err(|error| InvalidConfigurationException(error.to_string()))?;
        for (index, line) in yaml.lines().enumerate() {
            output.push_str(&" ".repeat(indent));
            output.push_str(if is_section {
                line.trim_end_matches(" null")
            } else {
                line
            });
            if index == 0 {
                for text in inline.iter().flatten() {
                    output.push_str(" # ");
                    output.push_str(text);
                }
            }
            output.push('\n');
        }
        if is_section {
            emit_section(config, options, &full_path, indent + options.indent, output)?;
        }
    }
    Ok(())
}

impl FileConfiguration for YamlConfiguration {
    fn save_to_string(&self) -> Result<String, InvalidConfigurationException> {
        let mut output = String::new();
        let options = &self.yaml_options;
        if options.file.parse_comments && !options.file.header.is_empty() {
            emit_comments(&mut output, 0, &options.file.header);
            output.push('\n');
        }
        emit_section(&self.config, options, "", 0, &mut output)?;
        if options.file.parse_comments
            && (!output.is_empty() || !options.file.footer.is_empty())
            && self.config.keys(false).is_empty()
        {
            output.push_str("{}\n");
        }
        if options.file.parse_comments {
            emit_comments(&mut output, 0, &options.file.footer);
        }
        Ok(output)
    }
    fn load_from_string(&mut self, contents: &str) -> Result<(), InvalidConfigurationException> {
        let contents = contents.strip_prefix('\u{feff}').unwrap_or(contents);
        if contents
            .chars()
            .take(self.yaml_options.code_point_limit.saturating_add(1))
            .count()
            > self.yaml_options.code_point_limit
        {
            return Err(InvalidConfigurationException(
                "YAML code point limit exceeded".into(),
            ));
        }
        let mut options = serde_saphyr::Options::default();
        options.legacy_octal_numbers = true;
        options.duplicate_keys = DuplicateKeyPolicy::LastWins;
        if let Some(budget) = &mut options.budget {
            budget.max_depth = 100;
        }
        let node: Option<YamlNode> = serde_saphyr::from_str_with_options(contents, options)
            .map_err(|error| InvalidConfigurationException(error.to_string()))?;
        let lines: Vec<_> = if self.yaml_options.file.parse_comments {
            contents.lines().collect()
        } else {
            Vec::new()
        };
        let mut staged = MemoryConfiguration {
            root: Default::default(),
            options: self.config.options,
            defaults: None,
        };
        let (header, footer) = match node {
            None if contents.lines().all(|line| !is_content(line)) => {
                (Vec::new(), preceding_comments(&lines, lines.len()))
            }
            Some(YamlNode::Mapping(nodes)) => {
                YamlConstructor(&self.serialization).load_section(
                    &mut staged,
                    "",
                    nodes,
                    &lines,
                )?;
                let first = lines
                    .iter()
                    .position(|line| is_content(line))
                    .unwrap_or(lines.len());
                let mut header = preceding_comments(&lines, first);
                if let Some(last_blank) = header.iter().rposition(Option::is_none) {
                    header.truncate(last_blank);
                    while header.first() == Some(&None) {
                        header.remove(0);
                    }
                } else {
                    header.clear();
                }
                (header, preceding_comments(&lines, lines.len()))
            }
            _ => {
                return Err(InvalidConfigurationException(
                    "Top level is not a Map".into(),
                ));
            }
        };
        self.config.root = staged.root;
        self.yaml_options.file.header = header;
        self.yaml_options.file.footer = footer;
        Ok(())
    }
}

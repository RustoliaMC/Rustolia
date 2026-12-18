use super::super::super::configuration::{YamlEntry, YamlMapping, YamlValue};
use crate::bukkit_api_systems::configuration::file::{FileConfiguration, YamlConfiguration};
use crate::bukkit_api_systems::configuration::{ConfigurationSection, Value, ValueMap};
use crate::config::CanvasConfig;
use serde_json::{Map, Value as JsonValue};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigParser {
    Properties,
    Yaml,
    CanvasSplit,
    PaperSplit,
}

pub struct ConfigWorld {
    pub name: String,
    pub folder: PathBuf,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ServerConfigValue {
    File(YamlMapping),
    Split(BTreeMap<String, YamlMapping>),
}

pub struct FoliaServerConfigProvider {
    files: Vec<(String, ConfigParser)>,
    hidden: Vec<String>,
}

impl Default for FoliaServerConfigProvider {
    fn default() -> Self {
        Self::new([], [])
    }
}

impl FoliaServerConfigProvider {
    pub fn from_system_properties(property: impl Fn(&str) -> Option<String>) -> Self {
        let list = |name| {
            property(name).map_or_else(Vec::new, |value| {
                split_java(&value, ',')
                    .into_iter()
                    .map(str::to_owned)
                    .collect()
            })
        };
        Self::new(
            list("spark.serverconfigs.extra"),
            list("spark.serverconfigs.hiddenpaths"),
        )
    }

    pub fn new(
        extra: impl IntoIterator<Item = String>,
        hidden: impl IntoIterator<Item = String>,
    ) -> Self {
        let files: Vec<_> = [
            ("server.properties", ConfigParser::Properties),
            ("bukkit.yml", ConfigParser::Yaml),
            ("spigot.yml", ConfigParser::Yaml),
            ("paper.yml", ConfigParser::Yaml),
            ("canvas/", ConfigParser::CanvasSplit),
            ("paper/", ConfigParser::PaperSplit),
            ("purpur.yml", ConfigParser::Yaml),
            ("pufferfish.yml", ConfigParser::Yaml),
        ]
        .into_iter()
        .map(|(file, parser)| (file.into(), parser))
        .chain(extra.into_iter().map(|file| (file, ConfigParser::Yaml)))
        .collect();
        let mut seen = std::collections::HashSet::new();
        for (file, _) in &files {
            assert!(seen.insert(file), "duplicate server config file {file}");
        }
        let hidden = [
            "database",
            "settings.bungeecord-addresses",
            "settings.velocity-support.secret",
            "proxies.velocity.secret",
            "server-ip",
            "motd",
            "resource-pack",
            "rcon<dot>password",
            "rcon<dot>ip",
            "level-seed",
            "world-settings.*.feature-seeds",
            "world-settings.*.seed-*",
            "feature-seeds",
            "seed-*",
        ]
        .into_iter()
        .map(str::to_owned)
        .chain(hidden)
        .collect();
        Self { files, hidden }
    }

    pub fn files(&self) -> &[(String, ConfigParser)] {
        &self.files
    }

    /// Publish the effective settings from the active configuration, with defaults.
    pub fn effective_canvas_server(&self, config: &CanvasConfig) -> io::Result<JsonValue> {
        let mut mapping = parse_yaml(&config.effective_server_yaml()?)?;
        self.filter_for_export(&mut mapping);
        Ok(mapping_to_json(mapping))
    }

    /// Reads the working directory layout and returns Spark's redacted JSON metadata.
    pub fn get(
        &self,
        root: &Path,
        worlds: &[ConfigWorld],
        on_error: impl FnMut(&str, &io::Error),
    ) -> Map<String, JsonValue> {
        self.collect(root, worlds, parse_config, on_error)
            .into_iter()
            .map(|(name, value)| {
                let json = match value {
                    ServerConfigValue::File(mapping) => mapping_to_json(mapping),
                    ServerConfigValue::Split(files) => JsonValue::Object(
                        files
                            .into_iter()
                            .map(|(key, value)| (key, mapping_to_json(value)))
                            .collect(),
                    ),
                };
                (name, json)
            })
            .collect()
    }

    pub fn poll(
        &self,
        root: &Path,
        worlds: &[ConfigWorld],
        parse: impl FnMut(&Path, ConfigParser) -> io::Result<Option<YamlMapping>>,
    ) -> io::Result<BTreeMap<String, ServerConfigValue>> {
        Ok(self
            .collect(root, worlds, parse, |_, _| {})
            .into_iter()
            .collect())
    }

    fn collect(
        &self,
        root: &Path,
        worlds: &[ConfigWorld],
        mut parse: impl FnMut(&Path, ConfigParser) -> io::Result<Option<YamlMapping>>,
        mut on_error: impl FnMut(&str, &io::Error),
    ) -> Vec<(String, ServerConfigValue)> {
        let mut output = Vec::new();
        for (name, parser) in &self.files {
            match self.load(root, worlds, name, *parser, &mut parse) {
                Ok(Some(value)) => output.push((name.clone(), value)),
                Ok(None) => {}
                Err(error) => on_error(name, &error),
            }
        }
        output
    }

    fn load(
        &self,
        root: &Path,
        worlds: &[ConfigWorld],
        name: &str,
        parser: ConfigParser,
        parse: &mut impl FnMut(&Path, ConfigParser) -> io::Result<Option<YamlMapping>>,
    ) -> io::Result<Option<ServerConfigValue>> {
        if matches!(parser, ConfigParser::Yaml | ConfigParser::Properties) {
            return Ok(parse(&root.join(name), parser)?.map(|mut mapping| {
                self.filter_for_export(&mut mapping);
                ServerConfigValue::File(mapping)
            }));
        }

        let config = root.join("config");
        if !config.exists() {
            return Ok(None);
        }
        let (global_key, global_file, defaults, world_file) = match parser {
            ConfigParser::CanvasSplit => (
                "canvas-server.yml",
                "canvas-server.yml",
                "canvas-worlds.yml",
                "canvas-patch.yml",
            ),
            _ => (
                "global.yml",
                "paper-global.yml",
                "paper-world-defaults.yml",
                "paper-world.yml",
            ),
        };

        let mut paths = vec![
            (global_key.to_owned(), config.join(global_file)),
            ("world-defaults.yml".to_owned(), config.join(defaults)),
        ];
        for world in worlds {
            let key = format!("{}.yml", world.name);
            let path = root.join(&world.folder).join(world_file);
            if let Some((_, old)) = paths.iter_mut().find(|(existing, _)| *existing == key) {
                *old = path;
            } else {
                paths.push((key, path));
            }
        }

        let mut nested = BTreeMap::new();
        for (key, path) in paths {
            if let Some(mut mapping) = parse(&path, ConfigParser::Yaml)? {
                self.filter_for_export(&mut mapping);
                nested.insert(key, mapping);
            }
        }
        Ok(Some(ServerConfigValue::Split(nested)))
    }

    pub fn filter(&self, mapping: &mut YamlMapping) {
        for path in &self.hidden {
            let pattern: Vec<_> = split_java(path, '.')
                .into_iter()
                .map(|part| part.replace("<dot>", "."))
                .collect();
            exclude(mapping, &pattern);
        }
    }

    fn filter_for_export(&self, mapping: &mut YamlMapping) {
        self.filter(mapping);
        exclude_credentials(mapping);
    }
}

fn exclude_credentials(mapping: &mut YamlMapping) {
    mapping.0.retain_mut(|entry| {
        let key = entry.key.to_ascii_lowercase();
        if key
            .split(|ch: char| !ch.is_ascii_alphanumeric())
            .any(|part| {
                [
                    "password",
                    "passwords",
                    "passwd",
                    "secret",
                    "secrets",
                    "token",
                    "tokens",
                    "credential",
                    "credentials",
                    "apikey",
                ]
                .into_iter()
                .any(|suffix| part.ends_with(suffix))
            })
            || [
                "api-key",
                "api_key",
                "api.key",
                "private-key",
                "private_key",
                "private.key",
            ]
            .into_iter()
            .any(|part| key.contains(part))
        {
            return false;
        }
        exclude_nested_credentials(&mut entry.value);
        true
    });
}

fn exclude_nested_credentials(value: &mut YamlValue) {
    match value {
        YamlValue::Mapping(mapping) => exclude_credentials(mapping),
        YamlValue::Sequence(items) => items.iter_mut().for_each(exclude_nested_credentials),
        _ => {}
    }
}

fn exclude(mapping: &mut YamlMapping, path: &[String]) {
    let Some((pattern, rest)) = path.split_first() else {
        return;
    };
    mapping.0.retain_mut(|entry| {
        let matches = match pattern.strip_suffix('*') {
            Some(prefix) => entry.key.starts_with(prefix),
            None => entry.key == *pattern,
        };
        if matches {
            if rest.is_empty() {
                return false;
            }
            if let YamlValue::Mapping(nested) = &mut entry.value {
                exclude(nested, rest);
            }
        }
        true
    });
}

fn split_java(input: &str, delimiter: char) -> Vec<&str> {
    let mut parts: Vec<_> = input.split(delimiter).collect();
    if !input.is_empty() {
        while parts.last() == Some(&"") {
            parts.pop();
        }
    }
    parts
}

fn parse_config(path: &Path, parser: ConfigParser) -> io::Result<Option<YamlMapping>> {
    if !path.exists() {
        return Ok(None);
    }
    let text = std::fs::read_to_string(path)?;
    let mapping = match parser {
        ConfigParser::Properties => parse_properties(&text)?,
        // Bukkit returns the empty configuration for an invalid YAML document.
        _ => parse_yaml(&text).unwrap_or_default(),
    };
    Ok(Some(mapping))
}

fn parse_yaml(text: &str) -> io::Result<YamlMapping> {
    let mut yaml = YamlConfiguration::default();
    yaml.load_from_string(text)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    Ok(bukkit_mapping(&yaml.values(false)))
}

fn bukkit_mapping(values: &ValueMap) -> YamlMapping {
    YamlMapping(
        values
            .iter()
            .map(|(key, value)| YamlEntry::new(key, bukkit_value(value)))
            .collect(),
    )
}

fn bukkit_value(value: &Value) -> YamlValue {
    match value {
        Value::Null => YamlValue::Null,
        Value::Boolean(value) => YamlValue::Bool(*value),
        Value::Int(value) => YamlValue::Integer((*value).into()),
        Value::Long(value) => YamlValue::Integer(*value),
        Value::Double(value) => YamlValue::Float(*value),
        Value::String(value) => YamlValue::String(value.clone()),
        Value::List(values) => YamlValue::Sequence(values.iter().map(bukkit_value).collect()),
        Value::Map(values) => YamlValue::Mapping(bukkit_mapping(values)),
        Value::Section(section) => YamlValue::Mapping(YamlMapping(
            section
                .entries()
                .map(|(key, data)| YamlEntry::new(key, bukkit_value(&data.value)))
                .collect(),
        )),
        Value::Serialized(value) => YamlValue::Mapping(bukkit_mapping(&value.tagged_map())),
    }
}

fn mapping_to_json(mapping: YamlMapping) -> JsonValue {
    JsonValue::Object(
        mapping
            .0
            .into_iter()
            .filter_map(|entry| {
                let key = entry.scalar_key()?.to_owned();
                (!matches!(entry.value, YamlValue::Null)).then(|| (key, value_to_json(entry.value)))
            })
            .collect(),
    )
}

fn value_to_json(value: YamlValue) -> JsonValue {
    match value {
        YamlValue::Null => JsonValue::Null,
        YamlValue::Bool(value) => value.into(),
        YamlValue::Integer(value) => value.into(),
        YamlValue::Float(value) => value.into(),
        YamlValue::String(value) => value.into(),
        YamlValue::Sequence(values) => {
            JsonValue::Array(values.into_iter().map(value_to_json).collect())
        }
        YamlValue::Mapping(value) => mapping_to_json(value),
    }
}

fn parse_properties(input: &str) -> io::Result<YamlMapping> {
    const SPACE: [char; 3] = [' ', '\t', '\x0c'];
    let mut entries = BTreeMap::new();
    let normalized = input.replace("\r\n", "\n");
    let mut lines = normalized.split_terminator(['\r', '\n']);
    while let Some(line) = lines.next() {
        let line = line.trim_start_matches(SPACE);
        if line.is_empty() || line.starts_with(['#', '!']) {
            continue;
        }
        let mut logical = line.to_owned();
        let mut tail = line;
        while tail.bytes().rev().take_while(|&byte| byte == b'\\').count() % 2 == 1 {
            logical.pop();
            let Some(next) = lines.next() else { break };
            tail = next.trim_start_matches(SPACE);
            logical.push_str(tail);
        }
        let mut escaped = false;
        let mut end = logical.len();
        for (index, ch) in logical.char_indices() {
            if !escaped && (matches!(ch, '=' | ':') || SPACE.contains(&ch)) {
                end = index;
                break;
            }
            escaped = !escaped && ch == '\\';
        }
        let rest = logical[end..].trim_start_matches(SPACE);
        let key = decode_property(&logical[..end])?;
        let value = decode_property(
            rest.strip_prefix(['=', ':'])
                .unwrap_or(rest)
                .trim_start_matches(SPACE),
        )?;
        let typed = match value.as_str() {
            "true" => YamlValue::Bool(true),
            "false" => YamlValue::Bool(false),
            _ if value.bytes().all(|ch| ch.is_ascii_digit()) => value
                .parse::<i64>()
                .map_or_else(|_| YamlValue::String(value), YamlValue::Integer),
            _ => YamlValue::String(value),
        };
        entries.insert(key, typed);
    }
    Ok(YamlMapping(
        entries
            .into_iter()
            .map(|(key, value)| YamlEntry::new(key, value))
            .collect(),
    ))
}

fn decode_property(text: &str) -> io::Result<String> {
    let mut units = Vec::new();
    let mut chars = text.chars();
    while let Some(ch) = chars.next() {
        let ch = if ch == '\\' {
            match chars.next() {
                Some('u') => {
                    let mut unit = 0;
                    for _ in 0..4 {
                        let digit =
                            chars.next().and_then(|ch| ch.to_digit(16)).ok_or_else(|| {
                                io::Error::new(
                                    io::ErrorKind::InvalidData,
                                    "malformed Unicode escape",
                                )
                            })?;
                        unit = unit * 16 + digit as u16;
                    }
                    units.push(unit);
                    continue;
                }
                Some('t') => '\t',
                Some('n') => '\n',
                Some('r') => '\r',
                Some('f') => '\x0c',
                Some(other) => other,
                None => break,
            }
        } else {
            ch
        };
        units.extend_from_slice(ch.encode_utf16(&mut [0; 2]));
    }
    String::from_utf16(&units).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn canvas_metadata_exports_loaded_defaults_and_filters_credentials_recursively() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("config");
        std::fs::create_dir(&dir).unwrap();
        let source = r#"
chunk-system: {optimize-treasure-map-locating: true}
networking: {player-info-send-interval: 120}
logs: {strip-ansi: true}
custom:
  secret: hidden
  Password: hidden
  authToken: hidden
  options: [{api-key: hidden, mode: local}, [{TOKEN: hidden, enabled: true}]]
"#;
        std::fs::write(dir.join("canvas-server.yml"), source).unwrap();
        let config = CanvasConfig::load(root.path()).unwrap();
        let provider = FoliaServerConfigProvider::default();
        let files = provider.get(root.path(), &[], |_, error| panic!("{error}"));
        let raw = &files["canvas/"]["canvas-server.yml"];
        assert_eq!(
            raw["custom"],
            json!({"options": [{"mode": "local"}, [{"enabled": true}]]})
        );
        let loaded = provider.effective_canvas_server(&config).unwrap();
        assert_eq!(loaded["region-scheduler"]["default-tick-rate"], json!(20.0));
        assert_eq!(
            loaded["networking"]["player-info-send-interval"],
            json!(120)
        );
        assert_eq!(
            loaded["chunk-system"]["optimize-treasure-map-locating"],
            json!(true)
        );
        assert_eq!(loaded["logs"]["strip-ansi"], json!(true));
        assert!(loaded.get("custom").is_none());
        assert_eq!(config.server.original_yaml(), source);
    }
}

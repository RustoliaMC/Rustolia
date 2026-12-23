//! Read-only Canvas and Paper configuration loading. Missing files use the server's
//! defaults. The original YAML is kept verbatim. A normalized export contains
//! every effective setting and omits comments and unknown keys.
//!
//! Canvas writes its own headers and field documentation, removes unknown
//! options and fills missing keys in the two base files during startup. Here
//! those changes apply in memory, leaving administrators' files untouched.
//! This uses serde-saphyr with bounded parsing rather than SnakeYAML. Custom
//! tags, non-finite numbers, null Java fields, aliases and unusual scalar
//! coercions can behave differently. This layer does not run post-load side
//! effects such as pruning logs, changing player state or looking up entities.

mod drops;
mod tracking;
pub use tracking::{TrackingRange, TrackingRanges};
mod fields;
mod log_cleaner;
mod paper_canvas;
mod reload;
mod time_span;
mod validate;
mod validation;

pub use drops::{
    ChunkDelivery, MapSettings, Phantoms, PillagerPatrols, PortalSettings, StatSettings, TntSettings,
    WanderingTrader,
};
pub(crate) use drops::{
    CommandBlockPermissions, DEFAULT_SPAWN_CAPS, DEFAULT_SPAWN_TICKS, EnvironmentSettings,
    GameplaySettings, LootableSettings, spawn_caps, time_affects_all_worlds,
};
pub use fields::*;
pub use log_cleaner::{CleanReport, clean_startup_logs};
pub use paper_canvas::{
    AntiXraySettings, DimensionConfig, MoonriseSettings, PaperConfig, PaperDocument,
    WatchdogSettings, WorldUnloadState,
};
pub use reload::{
    CANVAS_CONFIG_VERSION, ConfigChange, ConfigReloadReport, ConfigReloader, LiveDimensionConfig,
    LiveServerConfig, LiveServerSnapshot,
};

pub use time_span::{TimeSpan, TimeUnit};
pub use validation::{NumberComparison, StringType, StringValidation, Type};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::fs;
use std::io;
use std::ops::Deref;
use std::path::Path;

#[derive(Clone, Debug, Default)]
pub struct CanvasConfig {
    pub server: ConfigDocument<ServerConfig>,
    pub worlds: ConfigDocument<WorldConfig>,
    pub paper: PaperConfig,
    pub console_strip_ansi: bool,
}

/// Typed settings plus the original source document. For a dimension the
/// source is just its sparse patch, while the settings include inherited keys.
#[derive(Clone, Debug, Default)]
pub struct ConfigDocument<T> {
    settings: T,
    source: String,
    ignored: Vec<String>,
}

impl<T> Deref for ConfigDocument<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.settings
    }
}

impl<T: Serialize> ConfigDocument<T> {
    /// Exact source for lossless round trips, including comments and unknowns.
    pub fn original_yaml(&self) -> &str {
        &self.source
    }

    /// Keys dropped by the base schema or skipped by the dimension patch.
    pub fn ignored_paths(&self) -> &[String] {
        &self.ignored
    }

    /// Serialize all effective values, including any defaults and inherited
    /// options. Use `original_yaml` to preserve a sparse dimension patch.
    pub fn normalized_yaml(&self) -> io::Result<String> {
        serde_saphyr::to_string(&self.settings).map_err(invalid)
    }
}

impl CanvasConfig {
    /// Read Canvas and Paper defaults relative to the server's working directory.
    pub fn load(root: impl AsRef<Path>) -> io::Result<Self> {
        let dir = root.as_ref().join("config");
        let server = read_optional(&dir.join("canvas-server.yml"))?;
        let worlds = read_optional(&dir.join("canvas-worlds.yml"))?;
        let mut config = Self::from_yaml(&server, &worlds)?;
        config.paper = PaperConfig::load(&dir)?;
        Ok(config)
    }

    pub fn from_yaml(server: &str, worlds: &str) -> io::Result<Self> {
        Self::from_yaml_with_validation(server, worlds, false)
    }

    fn from_yaml_with_validation(server: &str, worlds: &str, strict: bool) -> io::Result<Self> {
        let mut server = parse(server, &ServerConfig::default(), false, strict)
            .and_then(|doc| doc.validate().map(|()| doc))
            .map_err(|error| invalid(format!("canvas-server.yml: {error}")))?;
        let worlds = parse(worlds, &WorldConfig::default(), false, strict)
            .and_then(|doc| doc.validate().map(|()| doc))
            .map_err(|error| invalid(format!("canvas-worlds.yml: {error}")))?;
        let mut console_strip_ansi = false;
        if let Some(index) = server
            .ignored
            .iter()
            .position(|path| path == "logs.strip-ansi")
        {
            let value = parse_yaml(&server.source, strict)?;
            let mut configured = value["logs"]["strip-ansi"].clone();
            coerce(&Value::Bool(false), &mut configured, "logs.strip-ansi")?;
            console_strip_ansi = configured == Value::Bool(true);
            server.ignored.remove(index);
        }
        Ok(Self {
            server,
            worlds,
            console_strip_ansi,
            paper: PaperConfig::default(),
        })
    }

    /// Read `canvas-patch.yml` from a resolved dimension directory.
    pub fn for_dimension(
        &self,
        directory: impl AsRef<Path>,
    ) -> io::Result<ConfigDocument<WorldConfig>> {
        self.with_patch(&read_optional(
            &directory.as_ref().join("canvas-patch.yml"),
        )?)
    }

    /// Apply the dimension patch to this runtime's world settings. A failed
    /// read or validation leaves both configuration documents unchanged.
    pub fn apply_dimension(&mut self, directory: impl AsRef<Path>) -> io::Result<()> {
        self.worlds = self.for_dimension(directory)?;
        Ok(())
    }

    /// Resolve a dimension independently. Spawner delay ordering and projectile
    /// identifiers are checked here, after the patch can change either value.
    pub fn with_patch(&self, yaml: &str) -> io::Result<ConfigDocument<WorldConfig>> {
        self.patch_with_validation(yaml, false)
    }

    fn patch_with_validation(
        &self,
        yaml: &str,
        strict: bool,
    ) -> io::Result<ConfigDocument<WorldConfig>> {
        parse(yaml, &*self.worlds, true, strict)
            .and_then(|doc| doc.validate_dimension().map(|()| doc))
            .map_err(|error| invalid(format!("canvas-patch.yml: {error}")))
    }
}

fn invalid(error: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, error.to_string())
}

fn read_optional(path: &Path) -> io::Result<String> {
    match fs::read_to_string(path) {
        Err(err) if err.kind() == io::ErrorKind::NotFound => Ok(String::new()),
        Err(err) => Err(io::Error::new(
            err.kind(),
            format!("{}: {err}", path.display()),
        )),
        Ok(source) => Ok(source),
    }
}

fn parse<T: Serialize + DeserializeOwned>(
    source: &str,
    base: &T,
    patch: bool,
    strict: bool,
) -> io::Result<ConfigDocument<T>> {
    let mut values = serde_json::to_value(base).map_err(invalid)?;
    let mut ignored = Vec::new();
    let yaml = source.trim_start_matches('\u{feff}');
    if yaml
        .lines()
        .map(str::trim)
        .any(|line| !line.is_empty() && !line.starts_with('#'))
    {
        let document = parse_yaml(yaml, strict)?;
        if !document.is_object() {
            return Err(invalid("expected a YAML mapping"));
        }
        if strict
            && let Some(version) = document.get("_version")
            && !version.as_u64().is_some_and(|v| v <= CANVAS_CONFIG_VERSION)
        {
            return Err(invalid(format!(
                "_version must be an integer between 0 and {CANVAS_CONFIG_VERSION}"
            )));
        }
        merge(&mut values, document, "", patch || strict, &mut ignored)?;
    } else if !strict && !patch && yaml.contains(['#', '\r', '\n']) {
        // With processComments enabled SnakeYAML supplies an immutable
        // empty mapping for a comment-only file or a blank line. NodeDiff
        // cannot add missing defaults to it. A truly empty file instead
        // triggers flood fill, and comment-only patches need no mutation.
        return Err(invalid(
            "expected a YAML mapping or a completely empty file",
        ));
    }
    Ok(ConfigDocument {
        settings: serde_json::from_value(values).map_err(invalid)?,
        source: source.to_owned(),
        ignored,
    })
}

fn parse_yaml(source: &str, strict: bool) -> io::Result<Value> {
    let options = serde_saphyr::options! {
        duplicate_keys: if strict {
            serde_saphyr::DuplicateKeyPolicy::Error
        } else {
            serde_saphyr::DuplicateKeyPolicy::LastWins
        },
        strict_booleans: true,
        legacy_octal_numbers: true,
    };
    serde_saphyr::from_str_with_options(source.trim_start_matches('\u{feff}'), options)
        .map_err(invalid)
}

// Canvas NodeDiff repairs malformed sections in a solid config. Patchable
// configs replace non-mappings outright and then construct a typed object.
fn merge(
    base: &mut Value,
    input: Value,
    prefix: &str,
    patch: bool,
    ignored: &mut Vec<String>,
) -> io::Result<()> {
    let Value::Object(fields) = input else {
        return Err(invalid(format!("{prefix}: expected a section")));
    };
    for (name, mut value) in fields {
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}.{name}")
        };
        let Some(target) = base.get_mut(&name) else {
            ignored.push(path);
            continue;
        };
        if target.is_object() {
            if value.is_object() || patch {
                merge(target, value, &path, patch, ignored)?;
            }
            continue;
        }
        coerce(target, &mut value, &path)?;
        *target = value;
    }
    Ok(())
}

// SnakeYAML constructs scalars according to the target Java field type.
// In particular, sleep messages can contain numeric or boolean text.
fn coerce(target: &Value, value: &mut Value, path: &str) -> io::Result<()> {
    match (target, &mut *value) {
        (Value::Bool(_), Value::String(text)) => {
            *value = match text.to_ascii_lowercase().as_str() {
                "true" | "yes" | "on" => Value::Bool(true),
                "false" | "no" | "off" => Value::Bool(false),
                _ => return Err(invalid(format!("{path}: expected a boolean"))),
            };
        }
        (Value::Number(expected), Value::String(text)) => {
            let text = text.replace('_', "");
            *value = if expected.is_f64() {
                Value::from(
                    text.parse::<f64>()
                        .map_err(|_| invalid(format!("{path}: expected a number")))?,
                )
            } else {
                Value::from(
                    text.parse::<i64>()
                        .map_err(|_| invalid(format!("{path}: expected an integer")))?,
                )
            };
        }
        (Value::String(_), Value::Number(_) | Value::Bool(_)) => {
            *value = Value::String(value.to_string());
        }
        (Value::String(_), Value::String(text))
            if matches!(
                path,
                "region-scheduler.guard-severity"
                    | "chunk-system.fluid-post-processing-algorithm"
                    | "entities.entity-collision-mode"
            ) =>
        {
            text.make_ascii_uppercase()
        }
        (Value::Array(_), Value::Array(items)) => {
            let exemplar = if path.ends_with(".tick-region-affinity") {
                Value::from(0)
            } else {
                Value::from("")
            };
            for item in items {
                coerce(&exemplar, item, path)?;
            }
        }
        (Value::Bool(_), Value::Bool(_))
        | (Value::Number(_), Value::Number(_))
        | (Value::String(_), Value::String(_)) => {}
        _ => return Err(invalid(format!("{path}: incorrect value type"))),
    }
    Ok(())
}

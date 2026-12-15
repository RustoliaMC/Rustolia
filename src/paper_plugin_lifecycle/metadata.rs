use std::{error::Error, fmt, str::FromStr};

use serde_json::{Map, Value};

use super::permission::{Permission, PermissionDefault};

pub const PAPER_DESCRIPTOR: &str = "paper-plugin.yml";
pub const SPIGOT_DESCRIPTOR: &str = "plugin.yml";

pub(crate) type Mapping = Map<String, Value>;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PluginKind {
    Paper,
    Spigot,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DependencyPhase {
    Bootstrap,
    Server,
}

/// The direction is relative to the declaring plugin.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum LoadOrder {
    Before,
    After,
    #[default]
    Omit,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum EnablePhase {
    Startup,
    #[default]
    PostWorld,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Dependency {
    pub name: String,
    pub load: LoadOrder,
    pub required: bool,
    pub join_classpath: bool,
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct ApiVersion(i32, i32, i32);

impl ApiVersion {
    pub const CURRENT: Self = Self(26, 3, 0);
    pub const PAPER_MINIMUM: Self = Self(1, 19, 0);
}

impl FromStr for ApiVersion {
    type Err = MetadataError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let parts: Vec<_> = value.trim_end_matches('.').split('.').collect();
        let parsed = match parts.as_slice() {
            [major, minor] => Some((*major, *minor, "0")),
            [major, minor, patch] => Some((*major, *minor, *patch)),
            _ => None,
        };
        parsed
            .and_then(|(major, minor, patch)| {
                Some(Self(
                    major.parse().ok()?,
                    minor.parse().ok()?,
                    patch.parse().ok()?,
                ))
            })
            .ok_or_else(|| MetadataError::field("api-version", value))
    }
}

impl fmt::Display for ApiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum MetadataError {
    MissingDescriptor,
    InvalidYaml(String),
    InvalidField { field: String, value: String },
    UnsupportedFolia(String),
    UnsupportedApi(ApiVersion),
}

impl MetadataError {
    pub(crate) fn field(field: impl Into<String>, value: impl Into<String>) -> Self {
        Self::InvalidField {
            field: field.into(),
            value: value.into(),
        }
    }
}

impl fmt::Display for MetadataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingDescriptor => {
                write!(f, "missing {PAPER_DESCRIPTOR} or {SPIGOT_DESCRIPTOR}")
            }
            Self::InvalidYaml(error) => write!(f, "invalid descriptor YAML: {error}"),
            Self::InvalidField { field, value } => write!(f, "invalid {field}: {value}"),
            Self::UnsupportedFolia(name) => write!(f, "{name} is not marked as supporting Folia"),
            Self::UnsupportedApi(version) => write!(f, "unsupported API version {version}"),
        }
    }
}

impl Error for MetadataError {}

#[derive(Clone, Debug, PartialEq)]
pub struct PluginMeta {
    kind: PluginKind,
    name: String,
    version: String,
    main: String,
    pub bootstrapper: Option<String>,
    pub loader: Option<String>,
    pub open_classloader: bool,
    pub class_loader_of: Option<String>,
    pub api_version: Option<ApiVersion>,
    pub enable_phase: EnablePhase,
    pub provides: Vec<String>,
    pub description: Option<String>,
    pub authors: Vec<String>,
    pub contributors: Vec<String>,
    pub website: Option<String>,
    pub prefix: Option<String>,
    pub permissions: Vec<Permission>,
    pub permission_default: PermissionDefault,
    /// Invalid Spigot permission definitions are reported individually and skipped.
    pub permission_warnings: Vec<MetadataError>,
    pub libraries: Vec<String>,
    pub commands: Map<String, Value>,
    folia_supported: bool,
    bootstrap_dependencies: Vec<Dependency>,
    server_dependencies: Vec<Dependency>,
}

impl PluginMeta {
    /// Selects the Paper descriptor first, including when that descriptor is invalid.
    pub fn from_descriptors(
        paper: Option<&str>,
        spigot: Option<&str>,
    ) -> Result<Self, MetadataError> {
        if let Some(yaml) = paper {
            return Self::parse(PluginKind::Paper, yaml);
        }
        Self::parse(
            PluginKind::Spigot,
            spigot.ok_or(MetadataError::MissingDescriptor)?,
        )
    }

    pub fn parse(kind: PluginKind, yaml: &str) -> Result<Self, MetadataError> {
        let options = serde_saphyr::options! {
            duplicate_keys: serde_saphyr::DuplicateKeyPolicy::LastWins,
        };
        let root: Mapping = serde_saphyr::from_str_with_options(yaml, options)
            .map_err(|error| MetadataError::InvalidYaml(error.to_string()))?;
        let paper = kind == PluginKind::Paper;
        let name = required(&root, "name")?;
        validate_name(&name)?;
        let main = required(&root, "main")?;
        let version = required(&root, "version")?;
        let bootstrapper = if paper {
            string(&root, "bootstrapper")?
        } else {
            None
        };
        let loader = string(
            &root,
            if paper {
                "loader"
            } else {
                "paper-plugin-loader"
            },
        )?;
        for class in std::iter::once(&main)
            .chain(bootstrapper.iter())
            .chain(loader.iter().filter(|_| paper))
        {
            if class.is_empty()
                || (paper && !valid_namespace(class))
                || (!paper && class.starts_with("org.bukkit."))
            {
                return Err(MetadataError::field("class namespace", class));
            }
        }
        let version_string = string(&root, "api-version")?;
        let api_version = version_string
            .as_deref()
            .filter(|value| !value.trim().is_empty() && !value.eq_ignore_ascii_case("none"))
            .map(str::parse::<ApiVersion>)
            .transpose()?;
        if paper && api_version.is_none_or(|version| version < ApiVersion::PAPER_MINIMUM) {
            return Err(MetadataError::field(
                "api-version",
                "Paper plugins require 1.19 or newer",
            ));
        }
        let load = string(&root, "load")?.map(|load| {
            if paper {
                load
            } else {
                load.chars()
                    .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                    .collect()
            }
        });
        let enable_phase = match load.as_deref() {
            None => EnablePhase::PostWorld,
            Some(value) if value.eq_ignore_ascii_case("postworld") => EnablePhase::PostWorld,
            Some(value) if value.eq_ignore_ascii_case("startup") => EnablePhase::Startup,
            Some(value) => return Err(MetadataError::field("load", value)),
        };

        let mut authors = list(&root, "authors", paper)?;
        if let Some(author) = string(&root, "author")? {
            if paper {
                authors.push(author);
            } else {
                authors.insert(0, author);
            }
        }
        let folia = string(&root, "folia-supported")?;
        let canvas = string(&root, "canvas-supported")?;
        let is_true = |value: &str| value.eq_ignore_ascii_case("true");
        let folia_supported = if paper {
            let folia = flag(&root, "folia-supported", false)?;
            let canvas = flag(&root, "canvas-supported", false)?;
            folia || canvas
        } else if folia
            .as_deref()
            .is_none_or(|value| value.eq_ignore_ascii_case("false"))
        {
            canvas.as_deref().is_some_and(is_true)
        } else {
            folia.as_deref().is_some_and(is_true)
        };

        let (bootstrap_dependencies, server_dependencies) = if paper {
            paper_dependencies(&root)?
        } else {
            (Vec::new(), spigot_dependencies(&root)?)
        };
        let default_key = if paper {
            "defaultPerm"
        } else {
            "default-permission"
        };
        let permission_default = string(&root, default_key)?
            .and_then(|value| PermissionDefault::by_name(&value))
            .unwrap_or_default();
        let mut permissions = Vec::new();
        let mut permission_warnings = Vec::new();
        if let Some(map) = mapping(&root, "permissions")? {
            for (name, value) in map {
                if let Err(error) =
                    Permission::read(name, value, permission_default, &mut permissions)
                {
                    if paper {
                        return Err(error);
                    }
                    permission_warnings.push(error);
                }
            }
        }
        let mut provides = list(&root, "provides", paper)?;
        if !paper {
            provides
                .iter_mut()
                .for_each(|name| *name = name.replace(' ', "_"));
        }
        Ok(Self {
            kind,
            name,
            version,
            main,
            bootstrapper,
            loader,
            api_version,
            enable_phase,
            provides,
            folia_supported,
            authors,
            bootstrap_dependencies,
            server_dependencies,
            permission_default,
            permissions,
            permission_warnings,
            open_classloader: paper && flag(&root, "has-open-classloader", false)?,
            class_loader_of: if paper {
                None
            } else {
                string(&root, "class-loader-of")?
            },
            description: string(&root, "description")?,
            contributors: list(&root, "contributors", paper)?,
            website: string(&root, "website")?,
            prefix: string(&root, "prefix")?,
            libraries: if paper
                || string(&root, "paper-skip-libraries")?
                    .as_deref()
                    .is_some_and(is_true)
            {
                Vec::new()
            } else {
                list(&root, "libraries", false)?
            },
            commands: if paper {
                Map::new()
            } else {
                mapping(&root, "commands")?.cloned().unwrap_or_default()
            },
        })
    }

    pub fn kind(&self) -> PluginKind {
        self.kind
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn version(&self) -> &str {
        &self.version
    }
    pub fn main(&self) -> &str {
        &self.main
    }
    pub fn supports_folia(&self) -> bool {
        self.folia_supported
    }

    pub fn validate_for_canvas(&self) -> Result<(), MetadataError> {
        if !self.supports_folia() {
            return Err(MetadataError::UnsupportedFolia(self.name.clone()));
        }
        if let Some(version) = self
            .api_version
            .filter(|version| *version > ApiVersion::CURRENT)
        {
            return Err(MetadataError::UnsupportedApi(version));
        }
        Ok(())
    }

    pub fn dependencies(&self, phase: DependencyPhase) -> &[Dependency] {
        match phase {
            DependencyPhase::Bootstrap => &self.bootstrap_dependencies,
            DependencyPhase::Server => &self.server_dependencies,
        }
    }

    /// Resolve server dependency spellings against the host's plugin name lookup.
    pub fn resolve_server_dependency_names(
        &mut self,
        mut resolve: impl FnMut(&str) -> Option<String>,
    ) {
        for dependency in &mut self.server_dependencies {
            if let Some(name) = resolve(&dependency.name) {
                dependency.name = name;
            }
        }
    }
}

fn validate_name(name: &str) -> Result<(), MetadataError> {
    if matches!(name, "" | "." | "..")
        || !name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"_.-".contains(&byte))
        || ["bukkit", "minecraft", "mojang", "spigot", "paper"]
            .contains(&name.to_ascii_lowercase().as_str())
    {
        return Err(MetadataError::field("name", name));
    }
    Ok(())
}

pub fn valid_namespace(class: &str) -> bool {
    ![
        "net.minecraft.",
        "org.bukkit.",
        "io.papermc.paper.",
        "com.destroystokoyo.paper.",
    ]
    .iter()
    .any(|prefix| class.starts_with(prefix))
}

pub(crate) fn scalar(value: &Value) -> Option<String> {
    match value {
        Value::String(value) => Some(value.clone()),
        Value::Bool(_) | Value::Number(_) => Some(value.to_string()),
        _ => None,
    }
}

pub(crate) fn string(map: &Mapping, key: &str) -> Result<Option<String>, MetadataError> {
    map.get(key)
        .filter(|value| !value.is_null())
        .map(|value| scalar(value).ok_or_else(|| MetadataError::field(key, "expected a scalar")))
        .transpose()
}

fn required(map: &Mapping, key: &str) -> Result<String, MetadataError> {
    string(map, key)?
        .filter(|value| !value.trim().is_empty() && !value.chars().any(char::is_control))
        .ok_or_else(|| MetadataError::field(key, "missing or empty value"))
}

fn flag(map: &Mapping, key: &str, default: bool) -> Result<bool, MetadataError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(Value::Bool(value)) => Ok(*value),
        Some(Value::Number(value)) => Ok(value.as_i64() != Some(0)),
        Some(Value::String(value)) => match value.to_ascii_lowercase().as_str() {
            "true" | "t" | "yes" | "y" | "1" => Ok(true),
            "false" | "f" | "no" | "n" | "0" => Ok(false),
            _ => Err(MetadataError::field(key, value)),
        },
        _ => Err(MetadataError::field(key, "expected a boolean")),
    }
}

fn mapping<'a>(map: &'a Mapping, key: &str) -> Result<Option<&'a Mapping>, MetadataError> {
    map.get(key)
        .filter(|value| !value.is_null())
        .map(|value| {
            value
                .as_object()
                .ok_or_else(|| MetadataError::field(key, "expected a mapping"))
        })
        .transpose()
}

fn list(map: &Mapping, key: &str, scalar_allowed: bool) -> Result<Vec<String>, MetadataError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(Vec::new()),
        Some(Value::Array(list)) => list
            .iter()
            .map(|value| {
                scalar(value)
                    .ok_or_else(|| MetadataError::field(key, "expected scalar list entries"))
            })
            .collect(),
        Some(value) if scalar_allowed => scalar(value)
            .map(|value| vec![value])
            .ok_or_else(|| MetadataError::field(key, "expected a list or scalar")),
        _ => Err(MetadataError::field(key, "expected a list")),
    }
}

fn paper_dependencies(root: &Mapping) -> Result<(Vec<Dependency>, Vec<Dependency>), MetadataError> {
    if let Some(Value::Object(dependencies)) = root.get("dependencies") {
        let mut bootstrap = Vec::new();
        let mut server = Vec::new();
        for (phase, value) in dependencies {
            let target = match phase.to_ascii_lowercase().as_str() {
                "bootstrap" => &mut bootstrap,
                "server" => &mut server,
                _ => return Err(MetadataError::field("dependencies", phase)),
            };
            let entries = value
                .as_object()
                .ok_or_else(|| MetadataError::field(phase, "expected a mapping"))?;
            for (name, value) in entries {
                let node = value
                    .as_object()
                    .ok_or_else(|| MetadataError::field(name, "expected dependency settings"))?;
                let load = match string(node, "load")?.as_deref() {
                    None => LoadOrder::Omit,
                    Some(order) => match order.to_ascii_uppercase().as_str() {
                        "BEFORE" => LoadOrder::Before,
                        "AFTER" => LoadOrder::After,
                        "OMIT" => LoadOrder::Omit,
                        _ => return Err(MetadataError::field("dependency load", order)),
                    },
                };
                target.push(Dependency {
                    name: name.clone(),
                    load,
                    required: flag(node, "required", true)?,
                    join_classpath: flag(node, "join-classpath", true)?,
                });
            }
        }
        return Ok((bootstrap, server));
    }

    let mut bootstrap = Vec::new();
    let mut server = Vec::new();
    for (key, load) in [
        ("dependencies", LoadOrder::Omit),
        ("load-after", LoadOrder::Before),
        ("load-before", LoadOrder::After),
    ] {
        let entries = match root.get(key) {
            None | Some(Value::Null) => continue,
            Some(Value::Array(entries)) => entries,
            _ => return Err(MetadataError::field(key, "expected a list")),
        };
        for entry in entries {
            let node = entry
                .as_object()
                .ok_or_else(|| MetadataError::field(key, "expected a mapping"))?;
            let name = required(node, "name")?;
            let target = if flag(node, "bootstrap", false)? {
                &mut bootstrap
            } else {
                &mut server
            };
            let dependency = dependency_entry(target, name);
            if load == LoadOrder::Omit {
                dependency.required |= flag(node, "required", false)?;
                dependency.join_classpath = true;
            } else {
                dependency.load = load;
            }
        }
    }
    Ok((bootstrap, server))
}

fn spigot_dependencies(root: &Mapping) -> Result<Vec<Dependency>, MetadataError> {
    let mut dependencies = Vec::new();
    for (key, load) in [
        ("depend", LoadOrder::Before),
        ("softdepend", LoadOrder::Before),
        ("loadbefore", LoadOrder::After),
    ] {
        for name in list(root, key, false)? {
            let dependency = dependency_entry(&mut dependencies, name.replace(' ', "_"));
            dependency.load = load;
            dependency.required |= key == "depend";
            dependency.join_classpath |= key != "loadbefore";
        }
    }
    Ok(dependencies)
}

fn dependency_entry(entries: &mut Vec<Dependency>, name: String) -> &mut Dependency {
    let index = entries
        .iter()
        .position(|entry| entry.name == name)
        .unwrap_or_else(|| {
            let index = entries.len();
            entries.push(Dependency {
                name,
                load: LoadOrder::Omit,
                required: false,
                join_classpath: false,
            });
            index
        });
    &mut entries[index]
}

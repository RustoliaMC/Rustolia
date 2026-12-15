use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::{
    Deserialize, Deserializer,
    de::{self, IgnoredAny, MapAccess, SeqAccess, Visitor},
};
use serde_json::Value;
use serde_saphyr::Tagged;

use super::super::util::permissions::{Permission, PermissionDefault};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PluginLoadOrder {
    Startup,
    #[default]
    PostWorld,
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum PluginAwareness {
    Utf8,
    Unknown(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvalidDescriptionException(pub String);

impl fmt::Display for InvalidDescriptionException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl std::error::Error for InvalidDescriptionException {}

pub type CommandDescription = BTreeMap<String, Value>;

#[derive(Clone, Debug, PartialEq)]
pub struct PluginDescriptionFile {
    pub raw_name: String,
    pub name: String,
    pub version: String,
    pub main: String,
    pub provides: Vec<String>,
    pub depend: Vec<String>,
    pub soft_depend: Vec<String>,
    pub load_before: Vec<String>,
    pub load_order: PluginLoadOrder,
    pub class_loader_of: Option<String>,
    pub website: Option<String>,
    pub description: Option<String>,
    pub authors: Vec<String>,
    pub contributors: Vec<String>,
    pub prefix: Option<String>,
    pub api_version: Option<String>,
    pub default_permission: PermissionDefault,
    pub permissions: Vec<Permission>,
    pub commands: BTreeMap<String, CommandDescription>,
    pub awareness: BTreeSet<PluginAwareness>,
    pub libraries: Vec<String>,
    pub paper_plugin_loader: Option<String>,
    pub folia_supported: bool,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "kebab-case")]
struct Descriptor {
    name: Option<String>,
    version: Option<String>,
    main: Option<String>,
    provides: Option<Vec<String>>,
    depend: Option<Vec<String>>,
    #[serde(rename = "softdepend")]
    soft_depend: Option<Vec<String>>,
    #[serde(rename = "loadbefore")]
    load_before: Option<Vec<String>>,
    load: Option<String>,
    class_loader_of: Option<String>,
    website: Option<String>,
    description: Option<String>,
    author: Option<String>,
    authors: Option<Vec<String>>,
    contributors: Option<Vec<String>>,
    prefix: Option<String>,
    api_version: Option<String>,
    default_permission: Option<String>,
    permissions: Option<BTreeMap<String, Option<PermissionFields>>>,
    commands: Option<BTreeMap<String, Option<CommandDescription>>>,
    awareness: Option<Vec<Tagged<IgnoredAny>>>,
    libraries: Option<Vec<String>>,
    paper_plugin_loader: Option<String>,
    paper_skip_libraries: Option<String>,
    folia_supported: Option<String>,
    canvas_supported: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct PermissionFields {
    description: Option<String>,
    default: Option<String>,
    children: Option<PermissionChildren>,
}

enum PermissionChildren {
    List(Vec<String>),
    Mapping(BTreeMap<String, PermissionChild>),
}

enum PermissionChild {
    Enabled(bool),
    Nested(PermissionFields),
}

impl<'de> Deserialize<'de> for PermissionChildren {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ChildrenVisitor;

        impl<'de> Visitor<'de> for ChildrenVisitor {
            type Value = PermissionChildren;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a list or map of child permissions")
            }

            fn visit_seq<A: SeqAccess<'de>>(self, sequence: A) -> Result<Self::Value, A::Error> {
                Vec::deserialize(de::value::SeqAccessDeserializer::new(sequence))
                    .map(PermissionChildren::List)
            }

            fn visit_map<A: MapAccess<'de>>(self, mapping: A) -> Result<Self::Value, A::Error> {
                BTreeMap::deserialize(de::value::MapAccessDeserializer::new(mapping))
                    .map(PermissionChildren::Mapping)
            }
        }

        deserializer.deserialize_any(ChildrenVisitor)
    }
}

impl<'de> Deserialize<'de> for PermissionChild {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ChildVisitor;

        impl<'de> Visitor<'de> for ChildVisitor {
            type Value = PermissionChild;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a boolean or child permission definition")
            }

            fn visit_bool<E: de::Error>(self, value: bool) -> Result<Self::Value, E> {
                Ok(PermissionChild::Enabled(value))
            }

            fn visit_map<A: MapAccess<'de>>(self, mapping: A) -> Result<Self::Value, A::Error> {
                PermissionFields::deserialize(de::value::MapAccessDeserializer::new(mapping))
                    .map(PermissionChild::Nested)
            }
        }

        deserializer.deserialize_any(ChildVisitor)
    }
}

struct PluginDescriptionResolver;

impl PluginDescriptionResolver {
    fn read(yaml: &str) -> Result<Descriptor, InvalidDescriptionException> {
        let options = serde_saphyr::options! {
            duplicate_keys: serde_saphyr::DuplicateKeyPolicy::LastWins,
        };
        serde_saphyr::from_str_with_options(yaml, options)
            .map_err(|error| InvalidDescriptionException(error.to_string()))
    }
}

impl PluginDescriptionFile {
    pub fn from_yaml(yaml: &str) -> Result<Self, InvalidDescriptionException> {
        let source = PluginDescriptionResolver::read(yaml)?;
        let required = |value: Option<String>, key| {
            value.ok_or_else(|| InvalidDescriptionException(format!("{key} is not defined")))
        };
        let raw_name = required(source.name, "name")?;
        if raw_name.is_empty()
            || !raw_name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b" _.-".contains(&byte))
        {
            return Err(InvalidDescriptionException(format!(
                "invalid plugin name {raw_name:?}"
            )));
        }
        let name = raw_name.replace(' ', "_");
        let version = required(source.version, "version")?;
        let main = required(source.main, "main")?;
        if main.starts_with("org.bukkit.") {
            return Err(InvalidDescriptionException(
                "main is within the org.bukkit namespace".into(),
            ));
        }

        let load_order = match source.load.as_deref() {
            None => PluginLoadOrder::PostWorld,
            Some(value) => {
                let value: String = value
                    .to_uppercase()
                    .chars()
                    .filter(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                    .collect();
                match value.as_str() {
                    "STARTUP" => PluginLoadOrder::Startup,
                    "POSTWORLD" => PluginLoadOrder::PostWorld,
                    _ => return Err(InvalidDescriptionException("invalid load order".into())),
                }
            }
        };
        let default_permission =
            parse_default(source.default_permission.as_deref(), PermissionDefault::Op)?;
        let mut permissions = Vec::new();
        for (name, fields) in source.permissions.unwrap_or_default() {
            load_permission(
                name,
                fields.unwrap_or_default(),
                default_permission,
                &mut permissions,
            )?;
        }
        let mut commands = BTreeMap::new();
        for (name, fields) in source.commands.unwrap_or_default() {
            let fields = fields
                .unwrap_or_default()
                .into_iter()
                .filter_map(|(key, mut value)| {
                    if let Value::Array(items) = &mut value {
                        items.retain(|item| !item.is_null());
                    }
                    (!value.is_null()).then_some((key, value))
                })
                .collect();
            commands.insert(name, fields);
        }
        let awareness = source
            .awareness
            .unwrap_or_default()
            .into_iter()
            .map(|Tagged(_, tag)| match tag.as_deref() {
                Some("!@UTF8") => Ok(PluginAwareness::Utf8),
                Some(tag) if tag.starts_with("!@") => Ok(PluginAwareness::Unknown(tag[2..].into())),
                _ => Err(InvalidDescriptionException(
                    "awareness entries require !@ tags".into(),
                )),
            })
            .collect::<Result<_, _>>()?;
        let authors = source
            .author
            .into_iter()
            .chain(source.authors.unwrap_or_default())
            .collect();
        let names = |values: Option<Vec<String>>| {
            values
                .unwrap_or_default()
                .into_iter()
                .map(|value| value.replace(' ', "_"))
                .collect()
        };
        let truthy = |value: &str| value.eq_ignore_ascii_case("true");
        let libraries = if source.paper_skip_libraries.as_deref().is_some_and(truthy) {
            Vec::new()
        } else {
            source.libraries.unwrap_or_default()
        };
        let folia_supported = source
            .folia_supported
            .as_deref()
            .filter(|value| !value.eq_ignore_ascii_case("false"))
            .or(source.canvas_supported.as_deref())
            .is_some_and(truthy);

        Ok(Self {
            raw_name,
            name,
            version,
            main,
            load_order,
            default_permission,
            permissions,
            commands,
            authors,
            libraries,
            provides: names(source.provides),
            depend: names(source.depend),
            soft_depend: names(source.soft_depend),
            load_before: names(source.load_before),
            class_loader_of: source.class_loader_of,
            website: source.website,
            description: source.description,
            contributors: source.contributors.unwrap_or_default(),
            prefix: source.prefix,
            api_version: source.api_version,
            awareness,
            paper_plugin_loader: source.paper_plugin_loader,
            folia_supported,
        })
    }

    pub fn full_name(&self) -> String {
        format!("{} v{}", self.name, self.version)
    }
}

fn parse_default(
    value: Option<&str>,
    fallback: PermissionDefault,
) -> Result<PermissionDefault, InvalidDescriptionException> {
    match value {
        None => Ok(fallback),
        Some(value) => PermissionDefault::by_name(value).ok_or_else(|| {
            InvalidDescriptionException(format!("invalid permission default {value:?}"))
        }),
    }
}

fn load_permission(
    name: String,
    fields: PermissionFields,
    fallback: PermissionDefault,
    output: &mut Vec<Permission>,
) -> Result<(), InvalidDescriptionException> {
    let default = parse_default(fields.default.as_deref(), fallback)?;
    let children = match fields.children {
        None => BTreeMap::new(),
        Some(PermissionChildren::List(names)) => names
            .into_iter()
            .map(|name| (name.to_lowercase(), true))
            .collect(),
        Some(PermissionChildren::Mapping(entries)) => {
            let mut children = BTreeMap::new();
            for (name, child) in entries {
                let name = name.to_lowercase();
                let enabled = match child {
                    PermissionChild::Enabled(enabled) => enabled,
                    PermissionChild::Nested(fields) => {
                        load_permission(name.clone(), fields, default, output)?;
                        true
                    }
                };
                children.insert(name, enabled);
            }
            children
        }
    };
    output.push(Permission {
        name: name.to_lowercase(),
        description: fields.description.unwrap_or_default(),
        default,
        children,
    });
    Ok(())
}

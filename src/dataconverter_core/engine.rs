//! Ordered converter, walker and hook execution.

use crate::nbt::{Compound, Tag};
use serde_json::{Map, Value as Json};
use std::{collections::BTreeMap, fmt, sync::Arc};

use super::{
    registry::{DataKind, DataShape, MCTypeRegistry},
    types::{self, MAX_DEPTH, MapType, Types, Value},
    versions::{BREAKPOINTS, EncodedVersion, MCVersionRegistry, MIN_VERSION, end_of_version},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Error {
    DepthLimit,
    UnsupportedValue(&'static str),
    UnregisteredVersion(EncodedVersion),
    UnsupportedVersion(i32),
    UnsupportedType(&'static str),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DepthLimit => f.write_str("data conversion depth limit exceeded"),
            Self::UnsupportedValue(reason) => f.write_str(reason),
            Self::UnregisteredVersion(version) => write!(
                f,
                "converter version {}.{} is not registered",
                super::versions::major_version(*version),
                super::versions::version_step(*version)
            ),
            Self::UnsupportedVersion(version) => {
                write!(f, "data version {version} is beyond the implemented range")
            }
            Self::UnsupportedType(kind) => write!(f, "unsupported data type {kind}"),
        }
    }
}

impl std::error::Error for Error {}
pub type Result<T> = std::result::Result<T, Error>;

type Rule = Arc<dyn Fn(&mut Value, &Conversion<'_>) -> Result<()> + Send + Sync>;
pub type Long2ObjectArraySortedMap<T> = BTreeMap<EncodedVersion, T>;
type VersionedRules = Long2ObjectArraySortedMap<Vec<Rule>>;

#[derive(Default)]
pub(crate) struct Rules {
    converters: VersionedRules,
    walkers: VersionedRules,
    identified_walkers: BTreeMap<String, VersionedRules>,
    hooks: Long2ObjectArraySortedMap<Vec<(Rule, Rule)>>,
}

impl MCTypeRegistry {
    /// Create an empty registry containing all Canvas type identities.
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_converter(
        &mut self,
        kind: DataKind,
        version: EncodedVersion,
        convert: impl Fn(&mut Value, &Conversion<'_>) -> Result<()> + Send + Sync + 'static,
    ) -> Result<()> {
        if !MCVersionRegistry::has_converter_step(version) {
            return Err(Error::UnregisteredVersion(version));
        }
        self.rules
            .entry(kind)
            .or_default()
            .converters
            .entry(version)
            .or_default()
            .push(Arc::new(convert));
        Ok(())
    }

    pub fn add_map_converter(
        &mut self,
        kind: DataKind,
        version: EncodedVersion,
        convert: impl Fn(&mut MapType, &Conversion<'_>) -> Result<()> + Send + Sync + 'static,
    ) -> Result<()> {
        self.add_converter(kind, version, move |value, ctx| {
            if let Some(map) = value.as_map_mut() {
                convert(map, ctx)?;
            }
            Ok(())
        })
    }

    pub fn add_converter_for_id(
        &mut self,
        kind: DataKind,
        version: EncodedVersion,
        id: impl Into<String>,
        convert: impl Fn(&mut MapType, &Conversion<'_>) -> Result<()> + Send + Sync + 'static,
    ) -> Result<()> {
        let id = id.into();
        self.add_map_converter(kind, version, move |map, ctx| {
            if map
                .get("id")
                .and_then(|value| ctx.format.string(value))
                .as_deref()
                == Some(id.as_str())
            {
                convert(map, ctx)?;
            }
            Ok(())
        })
    }

    pub fn add_walker(
        &mut self,
        kind: DataKind,
        minimum: EncodedVersion,
        walker: impl Fn(&mut Value, &Conversion<'_>) -> Result<()> + Send + Sync + 'static,
    ) {
        self.rules
            .entry(kind)
            .or_default()
            .walkers
            .entry(minimum)
            .or_default()
            .push(Arc::new(walker));
    }

    pub fn add_walker_for_id(
        &mut self,
        kind: DataKind,
        minimum: EncodedVersion,
        id: impl Into<String>,
        walker: impl Fn(&mut Value, &Conversion<'_>) -> Result<()> + Send + Sync + 'static,
    ) {
        self.rules
            .entry(kind)
            .or_default()
            .identified_walkers
            .entry(id.into())
            .or_default()
            .entry(minimum)
            .or_default()
            .push(Arc::new(walker));
    }

    pub fn has_walkers_for_id(&self, kind: DataKind, id: &str) -> bool {
        self.rules
            .get(&kind)
            .is_some_and(|rules| rules.identified_walkers.contains_key(id))
    }

    pub fn copy_walkers_for_id(
        &mut self,
        kind: DataKind,
        minimum: EncodedVersion,
        from: &str,
        to: &str,
    ) {
        let Some(rules) = self.rules.get_mut(&kind) else {
            return;
        };
        if let Some(walkers) = rules
            .identified_walkers
            .get(from)
            .and_then(|rules| floor(rules, minimum))
            .cloned()
        {
            rules
                .identified_walkers
                .entry(to.into())
                .or_default()
                .entry(minimum)
                .or_default()
                .extend(walkers);
        }
    }

    pub fn add_hook(
        &mut self,
        kind: DataKind,
        minimum: EncodedVersion,
        pre: impl Fn(&mut Value, &Conversion<'_>) -> Result<()> + Send + Sync + 'static,
        post: impl Fn(&mut Value, &Conversion<'_>) -> Result<()> + Send + Sync + 'static,
    ) {
        self.rules
            .entry(kind)
            .or_default()
            .hooks
            .entry(minimum)
            .or_default()
            .push((Arc::new(pre), Arc::new(post)));
    }
}

pub struct MCDataConverter {
    pub registry: MCTypeRegistry,
}

impl MCDataConverter {
    pub fn new(registry: MCTypeRegistry) -> Self {
        Self { registry }
    }

    pub fn convert_tag(&self, kind: DataKind, tag: &Tag, from: i32, to: i32) -> Result<Tag> {
        if from > to {
            types::check_nbt_depth(tag)?;
            return Ok(tag.clone());
        }
        let mut value = types::from_nbt(tag)?;
        self.convert(kind, &mut value, Types::Nbt, from, to)?;
        types::to_nbt(&value)
    }

    pub fn convert_compound(
        &self,
        kind: DataKind,
        data: Compound,
        from: i32,
        to: i32,
    ) -> Result<Compound> {
        match self.convert_tag(kind, &Tag::Compound(data), from, to)? {
            Tag::Compound(data) => Ok(data),
            _ => Err(Error::UnsupportedValue("expected NBT compound")),
        }
    }

    pub fn convert_json(
        &self,
        kind: DataKind,
        data: &Json,
        compressed: bool,
        from: i32,
        to: i32,
    ) -> Result<Json> {
        if from > to {
            types::check_json_depth(data)?;
            return Ok(data.clone());
        }
        let mut value = types::from_json_with_compression(data, compressed)?;
        let format = if compressed {
            Types::JsonCompressed
        } else {
            Types::Json
        };
        self.convert(kind, &mut value, format, from, to)?;
        types::to_json(&value)
    }

    pub fn convert_json_object(
        &self,
        kind: DataKind,
        data: Map<String, Json>,
        compressed: bool,
        from: i32,
        to: i32,
    ) -> Result<Map<String, Json>> {
        match self.convert_json(kind, &Json::Object(data), compressed, from, to)? {
            Json::Object(data) => Ok(data),
            _ => Err(Error::UnsupportedValue("expected JSON object")),
        }
    }

    pub fn convert(
        &self,
        kind: DataKind,
        value: &mut Value,
        format: Types,
        from: i32,
        to: i32,
    ) -> Result<()> {
        self.convert_with_subversion(
            kind,
            value,
            format,
            end_of_version(from.max(MIN_VERSION)),
            end_of_version(to),
        )
    }

    pub fn convert_with_subversion(
        &self,
        kind: DataKind,
        value: &mut Value,
        format: Types,
        from: EncodedVersion,
        to: EncodedVersion,
    ) -> Result<()> {
        types::check_value_depth(value)?;
        let mut current = from;
        for &breakpoint in BREAKPOINTS {
            if current > to {
                break;
            }
            if current >= breakpoint {
                continue;
            }
            let end = to.min(breakpoint - 1);
            // The vanilla entry point visits even an empty range directly
            // adjoining a breakpoint, running the old schema's walkers.
            Conversion {
                engine: self,
                format,
                from: current,
                to: end,
                depth: 0,
            }
            .run(kind, value)?;
            current = end;
            if current == to {
                break;
            }
        }
        if current < to {
            Conversion {
                engine: self,
                format,
                from: current,
                to,
                depth: 0,
            }
            .run(kind, value)?;
        }
        Ok(())
    }
}

#[derive(Clone, Copy)]
pub struct Conversion<'a> {
    engine: &'a MCDataConverter,
    pub format: Types,
    pub from: EncodedVersion,
    pub to: EncodedVersion,
    depth: usize,
}

fn floor<T>(table: &Long2ObjectArraySortedMap<T>, version: EncodedVersion) -> Option<&T> {
    table.range(..=version).next_back().map(|(_, value)| value)
}

impl Conversion<'_> {
    /// A nested walker runs the active interval directly. The root conversion
    /// has already applied all breakpoints.
    pub fn walk(&self, kind: DataKind, value: &mut Value) -> Result<()> {
        Self {
            depth: self.depth + 1,
            ..*self
        }
        .run(kind, value)
    }

    fn run(&self, kind: DataKind, value: &mut Value) -> Result<()> {
        if self.depth > MAX_DEPTH {
            return Err(Error::DepthLimit);
        }
        let shape = kind.shape();
        if matches!(shape, DataShape::Map | DataShape::IdentifiedMap) && value.as_map().is_none() {
            return Ok(());
        }
        let Some(rules) = self.engine.registry.rules.get(&kind) else {
            return Ok(());
        };
        let target_hooks = floor(&rules.hooks, self.to);
        for (&version, converters) in rules.converters.range((
            std::ops::Bound::Excluded(self.from),
            std::ops::Bound::Included(self.to),
        )) {
            for convert in converters {
                if let Some(hooks) = floor(&rules.hooks, version) {
                    for (pre, _) in hooks {
                        pre(value, self)?;
                    }
                }
                convert(value, self)?;
                if let Some(hooks) = target_hooks {
                    if shape == DataShape::Value {
                        for (_, post) in hooks {
                            post(value, self)?;
                        }
                    } else {
                        for (_, post) in hooks.iter().rev() {
                            post(value, self)?;
                        }
                    }
                }
            }
        }
        if shape == DataShape::Value {
            return Ok(());
        }
        if let Some(hooks) = target_hooks {
            for (pre, _) in hooks {
                pre(value, self)?;
            }
        }
        if let Some(walkers) = floor(&rules.walkers, self.to) {
            for walk in walkers {
                walk(value, self)?;
            }
        }
        if let Some(id) = value
            .as_map()
            .and_then(|map| self.format.string(map.get("id")?))
            && let Some(walkers) = rules
                .identified_walkers
                .get(&id)
                .and_then(|rules| floor(rules, self.to))
        {
            for walk in walkers {
                walk(value, self)?;
            }
        }
        if let Some(hooks) = target_hooks {
            for (_, post) in hooks.iter().rev() {
                post(value, self)?;
            }
        }
        Ok(())
    }
}

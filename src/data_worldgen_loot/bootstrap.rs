//! Registry keys, guarded holder lookup, and registration.

use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, btree_map::Entry};
use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    InvalidIdentifier(String),
    MissingRegistry(Identifier),
    MissingEntry(ResourceKey),
    Duplicate(ResourceKey),
    Unbound(Vec<ResourceKey>),
    InvalidData { subject: String, reason: String },
    Unreferenced(Vec<ResourceKey>),
    Cycle(Vec<ResourceKey>),
}

impl Error {
    pub(crate) fn data(subject: impl ToString, reason: impl ToString) -> Self {
        Self::InvalidData {
            subject: subject.to_string(),
            reason: reason.to_string(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidIdentifier(id) => write!(f, "invalid resource identifier {id:?}"),
            Self::MissingRegistry(id) => write!(f, "unknown registry {id}"),
            Self::MissingEntry(key) => write!(f, "no value registered for {key}"),
            Self::Duplicate(key) => write!(f, "duplicate registration for {key}"),
            Self::Unbound(keys) => write!(f, "unbound registry entries {keys:?}"),
            Self::InvalidData { subject, reason } => write!(f, "{subject}: {reason}"),
            Self::Unreferenced(keys) => write!(f, "unreferenced registry entries {keys:?}"),
            Self::Cycle(keys) => write!(f, "cyclic registry references {keys:?}"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Identifier {
    namespace: String,
    path: String,
}

impl Identifier {
    pub fn parse(input: &str) -> Result<Self> {
        let (namespace, path) = input.split_once(':').unwrap_or(("minecraft", input));
        let namespace = if namespace.is_empty() {
            "minecraft"
        } else {
            namespace
        };
        let is_base = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_.-".contains(&b);
        if path.is_empty()
            || namespace == ".."
            || !namespace.bytes().all(is_base)
            || !path.bytes().all(|b| is_base(b) || b == b'/')
        {
            return Err(Error::InvalidIdentifier(input.to_owned()));
        }
        Ok(Self {
            namespace: namespace.to_owned(),
            path: path.to_owned(),
        })
    }

    pub fn namespace(&self) -> &str {
        &self.namespace
    }

    pub fn path(&self) -> &str {
        &self.path
    }
}

impl fmt::Display for Identifier {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.namespace, self.path)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ResourceKey {
    pub registry: Identifier,
    pub id: Identifier,
}

impl ResourceKey {
    pub fn parse(registry: &str, id: &str) -> Result<Self> {
        Ok(Self {
            registry: Identifier::parse(registry)?,
            id: Identifier::parse(id)?,
        })
    }
}

impl fmt::Display for ResourceKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.registry, self.id)
    }
}

pub type RegistryEntries = BTreeMap<Identifier, Value>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Registries(BTreeMap<Identifier, RegistryEntries>);

impl Registries {
    /// Collect the winning pack entries, respecting packs below vanilla.
    pub fn worldgen_overlay(&self, overlay: &crate::datapack::DataPackOverlay) -> Result<Self> {
        let mut patch = Self::default();
        for kind in super::Registry::WORLDGEN {
            let registry = Identifier::parse(kind.path())?;
            let entries = overlay.registry_entries(&registry.to_string(), |id| {
                let name = id.to_string();
                Identifier::parse(&name).ok().is_some_and(|k| {
                    self.registry(&registry)
                        .is_some_and(|base| base.contains_key(&k))
                }) || match kind {
                    super::Registry::NoiseSettings => {
                        crate::worldgen_core::settings::NoiseGeneratorSettings::KEYS
                            .contains(&name.as_str())
                    }
                    super::Registry::Dimension => matches!(
                        name.as_str(),
                        "minecraft:overworld" | "minecraft:the_nether" | "minecraft:the_end"
                    ),
                    _ => false,
                }
            });
            for (id, value) in entries {
                patch
                    .0
                    .entry(registry.clone())
                    .or_default()
                    .insert(Identifier::parse(&id.to_string())?, value.clone());
            }
        }
        Ok(patch)
    }

    pub fn get(&self, key: &ResourceKey) -> Option<&Value> {
        self.0.get(&key.registry)?.get(&key.id)
    }

    pub fn registry(&self, id: &Identifier) -> Option<&RegistryEntries> {
        self.0.get(id)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&Identifier, &Identifier, &Value)> {
        self.0.iter().flat_map(|(registry, entries)| {
            entries.iter().map(move |(id, value)| (registry, id, value))
        })
    }

    /// Returns relative datapack paths for the registry values. Call this on the
    /// overlay alone when writing the trade rebalance patch.
    pub fn datapack_files(&self) -> Result<BTreeMap<String, &Value>> {
        let mut files = BTreeMap::new();
        for (registry, id, value) in self.iter() {
            let mut components = std::iter::once(id.namespace())
                .chain(registry.path().split('/'))
                .chain(id.path().split('/'));
            if components.any(|component| matches!(component, "" | "." | "..")) {
                return Err(Error::data(id, "invalid datapack path component"));
            }
            let path = format!(
                "data/{}/{}/{}.json",
                id.namespace(),
                registry.path(),
                id.path()
            );
            match files.entry(path) {
                Entry::Vacant(slot) => {
                    slot.insert(value);
                }
                Entry::Occupied(slot) => {
                    return Err(Error::data(slot.key(), "duplicate datapack path"));
                }
            }
        }
        Ok(files)
    }

    /// Overlay a patch's keys on a base registry set.
    pub fn with_overlay(mut self, patch: Self) -> Self {
        for (registry, entries) in patch.0 {
            self.0.entry(registry).or_default().extend(entries);
        }
        self
    }
}

pub struct RegistryLookup<'a> {
    registry: &'a Identifier,
    output: Option<&'a RegistryEntries>,
    base: Option<&'a RegistryEntries>,
}

impl<'a> RegistryLookup<'a> {
    pub fn get(&self, id: &Identifier) -> Option<&'a Value> {
        self.output
            .and_then(|entries| entries.get(id))
            .or_else(|| self.base.and_then(|entries| entries.get(id)))
    }

    pub fn get_or_err(&self, id: &Identifier) -> Result<&'a Value> {
        self.get(id).ok_or_else(|| {
            Error::MissingEntry(ResourceKey {
                registry: self.registry.clone(),
                id: id.clone(),
            })
        })
    }
}

pub trait BootstrapContextAccess {
    /// Queries registered values, with current output shadowing input values.
    fn lookup<'a>(&'a self, registry: &'a Identifier) -> Result<RegistryLookup<'a>>;

    /// Enumerates input values only, as Canvas's `listContextElements` does.
    fn list_context_elements(&self, registry: &Identifier) -> Result<&RegistryEntries>;
}

#[derive(Clone)]
pub struct BootstrapContext<'a> {
    base: &'a Registries,
    output: Registries,
    requested: BTreeSet<ResourceKey>,
}

impl<'a> BootstrapContext<'a> {
    pub fn new(base: &'a Registries) -> Self {
        Self {
            base,
            output: Registries::default(),
            requested: BTreeSet::new(),
        }
    }

    pub fn declare(&mut self, registry: Identifier) {
        self.output.0.entry(registry).or_default();
    }

    /// Returns a key that acts as a holder for a bound or forward-referenced value.
    pub fn reference(&mut self, key: ResourceKey) -> Result<ResourceKey> {
        if self.output.registry(&key.registry).is_some() {
            self.requested.insert(key.clone());
        } else {
            self.lookup(&key.registry)?.get_or_err(&key.id)?;
        }
        Ok(key)
    }

    pub fn register(&mut self, key: ResourceKey, value: Value) -> Result<ResourceKey> {
        let entries = self
            .output
            .0
            .get_mut(&key.registry)
            .ok_or_else(|| Error::MissingRegistry(key.registry.clone()))?;
        match entries.entry(key.id.clone()) {
            Entry::Vacant(entry) => {
                entry.insert(value);
                Ok(key)
            }
            Entry::Occupied(_) => Err(Error::Duplicate(key)),
        }
    }

    pub fn finish(self) -> Result<Registries> {
        let missing: Vec<_> = self
            .requested
            .into_iter()
            .filter(|key| self.output.get(key).is_none() && self.base.get(key).is_none())
            .collect();
        if missing.is_empty() {
            Ok(self.output)
        } else {
            Err(Error::Unbound(missing))
        }
    }

    /// Stages an entire provider so errors leave the caller's bootstrap unchanged.
    pub(crate) fn transaction<T>(&mut self, f: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let mut staged = self.clone();
        let value = f(&mut staged)?;
        *self = staged;
        Ok(value)
    }
}

impl BootstrapContextAccess for BootstrapContext<'_> {
    fn lookup<'a>(&'a self, registry: &'a Identifier) -> Result<RegistryLookup<'a>> {
        let output = self.output.registry(registry);
        let base = self.base.registry(registry);
        if output.is_none() && base.is_none() {
            return Err(Error::MissingRegistry(registry.clone()));
        }
        Ok(RegistryLookup {
            registry,
            output,
            base,
        })
    }

    fn list_context_elements(&self, registry: &Identifier) -> Result<&RegistryEntries> {
        self.base
            .registry(registry)
            .ok_or_else(|| Error::MissingRegistry(registry.clone()))
    }
}

pub(crate) fn validate_cycles(graph: &BTreeMap<ResourceKey, Vec<ResourceKey>>) -> Result<()> {
    let mut complete = BTreeSet::new();
    for (root, edges) in graph {
        if complete.contains(root) {
            continue;
        }
        let mut active = BTreeSet::from([root]);
        let mut path = vec![(root, edges.iter())];
        while let Some((node, targets)) = path.last_mut() {
            if let Some(target) = targets.next() {
                if active.contains(target) {
                    let mut cycle: Vec<_> = path.iter().map(|(key, _)| (*key).clone()).collect();
                    cycle.push(target.clone());
                    return Err(Error::Cycle(cycle));
                }
                if !complete.contains(target)
                    && let Some(edges) = graph.get(target)
                {
                    active.insert(target);
                    path.push((target, edges.iter()));
                }
            } else {
                complete.insert(*node);
                active.remove(node);
                path.pop();
            }
        }
    }
    Ok(())
}

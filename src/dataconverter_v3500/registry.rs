use super::*;
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Version {
    pub data_version: i32,
    pub step: i32,
}

impl Version {
    pub const fn new(data_version: i32, step: i32) -> Self {
        Self { data_version, step }
    }

    pub const fn end(data_version: i32) -> Self {
        Self::new(data_version, i32::MAX)
    }
}

/// Canvas conversion types, including the nested types used by the walkers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DataTypeId {
    Advancements,
    Biome,
    BlockName,
    BlockState,
    Chunk,
    Command,
    DataComponents,
    Entity,
    EntityChunk,
    EntityEquipment,
    EntityName,
    FlatBlockState,
    Hotbar,
    ItemName,
    ItemStack,
    Level,
    LightweightLevel,
    Options,
    Particle,
    Player,
    PoiChunk,
    Objective,
    Recipe,
    SavedDataMapData,
    SavedDataRaids,
    SavedDataRandomSequences,
    SavedDataScoreboard,
    SavedDataTickets,
    SavedDataWorldBorder,
    Structure,
    StructureFeature,
    Team,
    UntaggedSpawner,
    TextComponent,
    TileEntity,
    VillagerTrade,
    WorldGenSettings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegistrationKind {
    Converter,
    Walker,
}

type Operation = fn(&mut NbtValue, Context<'_>);

#[derive(Clone, Copy, Debug)]
pub struct VersionRegistration {
    pub version: Version,
    pub data_type: DataTypeId,
    pub id: Option<&'static str>,
    pub kind: RegistrationKind,
    operation: Operation,
}

impl VersionRegistration {
    /// Run this registration after the caller has selected its version and ID.
    pub fn apply(&self, value: &mut NbtValue, context: Context<'_>) {
        (self.operation)(value, context);
    }
}

/// Information emitted by Canvas when a chunk block entity is removed.
#[derive(Clone, Copy, Debug)]
pub struct BlockEntityRemoval<'a> {
    pub level_identifier: &'a str,
    pub id: &'a str,
    pub position: [i32; 3],
    pub persistent_data: Option<&'a MapTag>,
}

type RemovalHook<'a> = &'a dyn Fn(BlockEntityRemoval<'_>);

/// Versioned converters and schema walkers for the assembled Canvas sources.
pub struct VersionRegistry {
    versions: Vec<i32>,
    registrations: Vec<VersionRegistration>,
    by_type: HashMap<DataTypeId, Vec<usize>>,
}

impl Default for VersionRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl VersionRegistry {
    pub fn new() -> Self {
        let mut registry = Self {
            versions: Vec::new(),
            registrations: Vec::new(),
            by_type: HashMap::new(),
        };
        early::register(&mut registry);
        components::register(&mut registry);
        release::register(&mut registry);
        text::register(&mut registry);
        modern::register(&mut registry);
        latest::register(&mut registry);
        registry.registrations.sort_by_key(|r| r.version);
        for (index, entry) in registry.registrations.iter().enumerate() {
            registry
                .by_type
                .entry(entry.data_type)
                .or_default()
                .push(index);
        }
        registry
    }

    /// Includes schema versions whose Canvas registration body is empty.
    pub fn versions(&self) -> &[i32] {
        &self.versions
    }

    pub fn registrations(&self) -> &[VersionRegistration] {
        &self.registrations
    }

    pub(super) fn source(&mut self, version: i32) {
        self.versions.push(version);
    }

    pub(super) fn add(
        &mut self,
        version: Version,
        data_type: DataTypeId,
        id: Option<&'static str>,
        kind: RegistrationKind,
        operation: Operation,
    ) {
        self.registrations.push(VersionRegistration {
            version,
            data_type,
            id,
            kind,
            operation,
        });
    }

    /// Applies all steps with data versions in `(from, to]`.
    pub fn update(&self, kind: DataTypeId, value: &mut NbtValue, from: i32, to: i32) {
        self.update_steps(kind, value, Version::end(from), Version::end(to));
    }

    /// Applies the migration to a compound root, as used by file-level fixers.
    pub fn update_compound(
        &self,
        kind: DataTypeId,
        tag: MapTag,
        from: i32,
        to: i32,
    ) -> Result<MapTag, NbtValue> {
        let mut value = NbtValue::Compound(tag);
        self.update(kind, &mut value, from, to);
        match value {
            NbtValue::Compound(tag) => Ok(tag),
            value => Err(value),
        }
    }

    pub fn update_steps(&self, kind: DataTypeId, value: &mut NbtValue, from: Version, to: Version) {
        self.run(kind, value, from, to, None);
    }

    /// Same interval as `update_steps`, with an optional integration point for
    /// dispatching Canvas block-entity removal events.
    pub fn update_with_block_entity_removals(
        &self,
        kind: DataTypeId,
        value: &mut NbtValue,
        from: Version,
        to: Version,
        hook: &dyn Fn(BlockEntityRemoval<'_>),
    ) {
        self.run(kind, value, from, to, Some(hook));
    }

    fn run(
        &self,
        kind: DataTypeId,
        value: &mut NbtValue,
        from: Version,
        to: Version,
        removal_hook: Option<RemovalHook<'_>>,
    ) {
        // The points immediately preceding the Canvas breakpoints.
        const ENDS: [Version; 7] = [
            Version::new(3818, 4),
            Version::end(3818),
            Version::end(3839),
            Version::new(4290, 0),
            Version::end(4671),
            Version::end(4790),
            Version::end(4903),
        ];
        let mut start = from;
        for end in ENDS
            .into_iter()
            .filter(|end| from < *end && *end < to)
            .chain([to])
        {
            if start < end {
                Context {
                    registry: self,
                    from: start,
                    to: end,
                    depth: 0,
                    removal_hook,
                }
                .convert(kind, value);
                start = end;
            }
        }
    }
}

/// The current conversion interval. Nested walkers preserve this interval.
#[derive(Clone, Copy)]
pub struct Context<'a> {
    pub registry: &'a VersionRegistry,
    pub from: Version,
    pub to: Version,
    depth: usize,
    pub(super) removal_hook: Option<RemovalHook<'a>>,
}

impl<'a> Context<'a> {
    pub fn new(registry: &'a VersionRegistry, from: Version, to: Version) -> Self {
        Self {
            registry,
            from,
            to,
            depth: 0,
            removal_hook: None,
        }
    }

    pub fn convert(self, kind: DataTypeId, value: &mut NbtValue) {
        if self.from >= self.to || self.depth >= 512 {
            return;
        }
        let ctx = Self {
            depth: self.depth + 1,
            ..self
        };
        let entries = self
            .registry
            .by_type
            .get(&kind)
            .into_iter()
            .flatten()
            .filter_map(|&index| self.registry.registrations.get(index));
        for entry in entries.clone().filter(|r| {
            r.kind == RegistrationKind::Converter && self.from < r.version && r.version <= self.to
        }) {
            traversal::pre_walk(kind, value);
            if entry.id.is_none()
                || entry.id
                    == value
                        .as_map()
                        .and_then(|map| map.get("id"))
                        .and_then(NbtValue::as_str)
            {
                entry.apply(value, ctx);
            }
        }

        if !matches!(
            kind,
            DataTypeId::ItemName
                | DataTypeId::BlockName
                | DataTypeId::EntityName
                | DataTypeId::Biome
        ) {
            traversal::pre_walk(kind, value);
        }
        let id = value
            .as_map()
            .and_then(|map| map.get("id"))
            .and_then(NbtValue::as_str)
            .map(str::to_owned);
        let walkers =
            entries.filter(|r| r.kind == RegistrationKind::Walker && r.version <= self.to);
        for selector in [None, id.as_deref()]
            .into_iter()
            .take(if id.is_some() { 2 } else { 1 })
        {
            let matching = walkers.clone().filter(|r| r.id == selector);
            if let Some(version) = matching.clone().map(|r| r.version).max() {
                for entry in matching.filter(|r| r.version == version) {
                    entry.apply(value, ctx);
                }
            } else {
                traversal::walk(kind, selector, value, ctx);
            }
        }
    }

    pub fn field(self, kind: DataTypeId, map: &mut MapTag, key: &str) {
        if let Some(value) = map.get_mut(key) {
            self.convert(kind, value);
        }
    }
    pub fn list(self, kind: DataTypeId, map: &mut MapTag, key: &str) {
        if let Some(list) = map.list_mut(key) {
            for value in list {
                self.convert(kind, value);
            }
        }
    }
    pub fn path(self, kind: DataTypeId, map: &mut MapTag, path: &[&str]) {
        if let Some((key, parents)) = path.split_last() {
            let mut map = map;
            for parent in parents {
                let Some(next) = map.map_mut(parent) else {
                    return;
                };
                map = next;
            }
            self.field(kind, map, key);
        }
    }
    pub fn list_path(self, kind: DataTypeId, map: &mut MapTag, key: &str, path: &[&str]) {
        for element in map.maps_mut(key) {
            self.path(kind, element, path);
        }
    }
    pub fn fields(self, kind: DataTypeId, map: &mut MapTag, keys: &[&str]) {
        for key in keys {
            self.field(kind, map, key);
        }
    }
}

macro_rules! register {
    ($r:ident, $version:literal { $($step:literal $kind:ident $ty:ident $([$id:literal])? => $op:expr;)* }) => {
        $r.source($version);
        $($r.add(Version::new($version, $step), DataTypeId::$ty,
            register!(@id $($id)?), RegistrationKind::$kind, $op);)*
    };
    (@id $id:literal) => { Some($id) };
    (@id) => { None };
}

macro_rules! on_map {
    ($data:ident, $ctx:ident, $body:block) => {
        |value, $ctx| {
            if let Some($data) = value.as_map_mut() {
                $body
            }
        }
    };
    ($data:ident, $body:block) => {
        on_map!($data, _context, $body)
    };
}

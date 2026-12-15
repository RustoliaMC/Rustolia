use super::{MapTag, NbtValue, namespaced, schema};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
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

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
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
    Objective,
    Options,
    Particle,
    Player,
    PoiChunk,
    Recipe,
    SavedDataMapData,
    SavedDataScoreboard,
    SavedDataStructureFeatureIndices,
    Stats,
    Structure,
    StructureFeature,
    Team,
    TextComponent,
    TileEntity,
    UntaggedSpawner,
    VillagerTrade,
    WorldGenSettings,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegistrationKind {
    Converter,
    Walker,
    Hook,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct VersionRegistration {
    pub version: Version,
    pub data_type: DataTypeId,
    pub id: Option<&'static str>,
    pub kind: RegistrationKind,
}

#[derive(Clone, Copy, Default)]
pub struct VersionRegistry;

impl VersionRegistry {
    pub const fn new() -> Self {
        Self
    }

    /// Includes versions whose Canvas registration body is empty.
    pub fn versions(&self) -> &'static [i32] {
        schema::SOURCES
    }

    pub fn registrations(&self) -> impl Iterator<Item = VersionRegistration> {
        schema::converters()
            .chain(schema::walkers())
            .chain(schema::hooks())
    }

    pub fn update(&self, kind: DataTypeId, value: &mut NbtValue, from: i32, to: i32) {
        self.update_steps(kind, value, Version::end(from.max(99)), Version::end(to));
    }

    pub fn update_compound(&self, kind: DataTypeId, tag: MapTag, from: i32, to: i32) -> MapTag {
        let mut value = NbtValue::Compound(tag);
        self.update(kind, &mut value, from, to);
        match value {
            NbtValue::Compound(map) => map,
            _ => MapTag::new(),
        }
    }

    /// Applies converters in the interval (from, to], walking the schema at Canvas breakpoints.
    pub fn update_steps(
        &self,
        kind: DataTypeId,
        value: &mut NbtValue,
        mut from: Version,
        to: Version,
    ) {
        if from >= to {
            return;
        }
        for end in [Version::end(1450), Version::end(1451), to] {
            if from <= end && end <= to {
                Context::new(from, end, None).run(kind, value);
                from = end;
                if end == to {
                    break;
                }
            }
        }
    }
}

type Visitor<'a> = &'a dyn Fn(DataTypeId, &mut NbtValue);

#[derive(Clone, Copy)]
pub(crate) struct Context<'a> {
    pub from: Version,
    pub to: Version,
    depth: usize,
    pub json: bool,
    visitor: Option<Visitor<'a>>,
}

impl<'a> Context<'a> {
    pub(crate) fn new(from: Version, to: Version, visitor: Option<Visitor<'a>>) -> Self {
        Self {
            from,
            to,
            depth: 0,
            json: false,
            visitor,
        }
    }

    pub fn child(self, kind: DataTypeId, value: &mut NbtValue) {
        if let Some(visit) = self.visitor {
            visit(kind, value);
        } else {
            Self {
                depth: self.depth + 1,
                ..self
            }
            .run(kind, value);
        }
    }

    pub fn field(self, kind: DataTypeId, map: &mut MapTag, key: &str) {
        if let Some(value) = map.get_mut(key) {
            self.child(kind, value);
        }
    }

    pub fn list(self, kind: DataTypeId, map: &mut MapTag, key: &str) {
        if let Some(list) = map.list_mut(key) {
            for value in list {
                self.child(kind, value);
            }
        }
    }

    pub fn keys(self, kind: DataTypeId, map: &mut MapTag) {
        let mut renamed = Vec::new();
        for (key, value) in map.take_text_keys() {
            let mut name = NbtValue::from(key.clone());
            self.child(kind, &mut name);
            match name {
                NbtValue::String(name) if name != key => renamed.push((name, value)),
                _ => {
                    map.insert(key, value);
                }
            }
        }
        for (key, value) in renamed {
            map.insert(key, value);
        }
    }

    fn run(self, kind: DataTypeId, value: &mut NbtValue) {
        if self.depth > 128 {
            return;
        }
        for (rule, action) in schema::converter_actions()
            .filter(|(r, _)| r.data_type == kind && self.from < r.version && r.version <= self.to)
        {
            hook(kind, value, rule.version, false);
            if rule.id.is_none()
                || value
                    .as_map()
                    .and_then(|map| map.get("id"))
                    .and_then(NbtValue::as_str)
                    == rule.id
            {
                schema::convert(rule, action, value, self);
            }
            hook(kind, value, self.to, true);
        }

        if value.as_map().is_some() {
            hook(kind, value, self.to, false);
            let id = value.as_map().and_then(|map| map.string("id"));
            for scope in [None, id.as_deref()]
                .into_iter()
                .take(1 + usize::from(id.is_some()))
            {
                if let Some(version) = schema::walkers()
                    .filter(|r| r.data_type == kind && r.id == scope && r.version <= self.to)
                    .map(|r| r.version)
                    .max()
                {
                    super::walk::walk(kind, scope, version, value, self);
                }
            }
            hook(kind, value, self.to, true);
        }
    }
}

fn hook(kind: DataTypeId, value: &mut NbtValue, version: Version, post: bool) {
    use DataTypeId::*;
    if kind == Objective && version >= Version::new(1451, 6) {
        if let Some(map) = value.as_map_mut() {
            if post {
                super::stats::pack_objective(map);
            } else {
                super::stats::unpack_objective(map);
            }
        }
    }
    if post {
        return;
    }
    let minimum = match kind {
        BlockName | ItemName | ItemStack => 99,
        TileEntity => 704,
        Entity | EntityName => 705,
        Biome => 1125,
        _ => return,
    };
    if version.data_version < minimum {
        return;
    }
    let target = match kind {
        ItemStack | TileEntity | Entity => value.as_map_mut().and_then(|map| map.get_mut("id")),
        _ => Some(value),
    };
    if let Some(target) = target
        && let Some(name) = target.as_str()
    {
        let fixed = namespaced(name);
        if fixed != name {
            *target = fixed.into();
        }
    }
}

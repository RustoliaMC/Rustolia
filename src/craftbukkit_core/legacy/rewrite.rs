use super::super::util::{ClassTraverser, CraftNamespacedKey};
use super::{ApiVersion, CraftLegacy, LegacyError};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RequirePluginVersionData {
    pub min_inclusive: Option<ApiVersion>,
    pub max_inclusive: Option<ApiVersion>,
}

impl RequirePluginVersionData {
    pub fn test(self, version: ApiVersion) -> bool {
        self.min_inclusive.is_none_or(|min| min <= version)
            && self.max_inclusive.is_none_or(|max| max >= version)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RerouteArgumentType {
    Load,
    PluginName,
    PluginVersion,
    Compatibility(&'static str),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RerouteArgument {
    pub target: &'static str,
    pub source: &'static str,
    pub argument_type: RerouteArgumentType,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct RerouteReturn {
    pub descriptor: &'static str,
}

fn type_opcode(
    descriptor: &str,
    reference: u8,
    integer: u8,
    long: u8,
    float: u8,
    double: u8,
) -> Option<u8> {
    match descriptor.as_bytes().first()? {
        b'L' | b'[' => Some(reference),
        b'I' | b'B' | b'C' | b'Z' | b'S' => Some(integer),
        b'J' => Some(long),
        b'F' => Some(float),
        b'D' => Some(double),
        _ => None,
    }
}

impl RerouteArgument {
    pub fn load_opcode(self) -> Option<u8> {
        type_opcode(self.source, 25, 21, 22, 23, 24)
    }
    pub fn slots(self) -> u8 {
        if matches!(self.source, "J" | "D") {
            2
        } else {
            1
        }
    }
}
impl RerouteReturn {
    pub fn opcode(self) -> Option<u8> {
        if self.descriptor == "V" {
            Some(177)
        } else {
            type_opcode(self.descriptor, 176, 172, 173, 174, 175)
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RerouteGroup {
    General,
    Material,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RerouteMethodData {
    pub group: RerouteGroup,
    pub source_owner: &'static str,
    pub source_name: &'static str,
    pub source_descriptor: &'static str,
    pub static_call: bool,
    pub target_owner: &'static str,
    pub target_name: &'static str,
    pub target_descriptor: &'static str,
    pub in_bukkit: bool,
    pub versions: RequirePluginVersionData,
    pub arguments: Vec<RerouteArgument>,
    pub returns: RerouteReturn,
    pub required_compatibility: Option<&'static str>,
}

impl RerouteMethodData {
    pub fn bridge_name(&self) -> String {
        format!(
            "BUKKIT_CUSTOM_METHOD_{}_{}",
            self.target_owner.replace('/', "_"),
            self.target_name
        )
    }
    pub fn bridge_descriptor(&self) -> String {
        let mut output = String::from("(");
        for arg in &self.arguments {
            if arg.argument_type == RerouteArgumentType::Load {
                output.push_str(arg.source);
            }
        }
        output.push(')');
        output.push_str(
            self.source_descriptor
                .split_once(')')
                .map_or(self.returns.descriptor, |(_, result)| result),
        );
        output
    }
}

pub fn routes() -> &'static [RerouteMethodData] {
    static ROUTES: LazyLock<Vec<RerouteMethodData>> = LazyLock::new(|| {
        include_str!("../data/reroutes.tsv")
            .lines()
            .map(|line| {
                let columns: Vec<_> = line.split('\t').collect();
                let [
                    group,
                    owner,
                    name,
                    desc,
                    is_static,
                    target_owner,
                    target_name,
                    target_desc,
                    in_bukkit,
                    min,
                    max,
                    arguments,
                    returns,
                ] = columns.as_slice()
                else {
                    unreachable!("invalid reroute table")
                };
                let version = |input: &str| {
                    if input.is_empty() || input == "null" {
                        None
                    } else {
                        input.parse().ok()
                    }
                };
                let arguments = arguments
                    .split(',')
                    .filter(|arg| !arg.is_empty())
                    .map(|arg| {
                        let pieces: Vec<_> = arg.split(':').collect();
                        let [target, source, plugin_name, plugin_version, compatibility] =
                            pieces.as_slice()
                        else {
                            unreachable!("invalid arguments table")
                        };
                        let argument_type = match (*plugin_name, *plugin_version, *compatibility) {
                            ("true", _, _) => RerouteArgumentType::PluginName,
                            (_, "true", _) => RerouteArgumentType::PluginVersion,
                            (_, _, "null") => RerouteArgumentType::Load,
                            (_, _, compatibility) => {
                                RerouteArgumentType::Compatibility(compatibility)
                            }
                        };
                        RerouteArgument {
                            target,
                            source,
                            argument_type,
                        }
                    })
                    .collect();
                RerouteMethodData {
                    group: if *group == "reroute" {
                        RerouteGroup::General
                    } else {
                        RerouteGroup::Material
                    },
                    source_owner: owner,
                    source_name: name,
                    source_descriptor: desc,
                    static_call: *is_static == "true",
                    target_owner,
                    target_name,
                    target_descriptor: target_desc,
                    in_bukkit: *in_bukkit == "true",
                    versions: RequirePluginVersionData {
                        min_inclusive: version(min),
                        max_inclusive: version(max),
                    },
                    arguments,
                    returns: RerouteReturn {
                        descriptor: returns,
                    },
                    required_compatibility: None,
                }
            })
            .collect()
    });
    &ROUTES
}

pub struct RerouteBuilder {
    entries: Vec<RerouteMethodData>,
    compatibility: BTreeSet<String>,
}

impl RerouteBuilder {
    pub fn new(compatibility: impl IntoIterator<Item = String>) -> Self {
        Self {
            entries: Vec::new(),
            compatibility: compatibility.into_iter().collect(),
        }
    }

    /// Adds the result of resolving the Java reroute annotations against their declaring class.
    pub fn add(&mut self, data: RerouteMethodData, do_not_reroute: bool) -> bool {
        if do_not_reroute
            || data
                .required_compatibility
                .is_some_and(|key| !self.compatibility.contains(key))
        {
            return false;
        }
        self.entries.push(data);
        true
    }

    pub fn build(self) -> Reroute {
        Reroute {
            entries: self.entries,
        }
    }
}

#[derive(Default)]
pub struct Reroute {
    entries: Vec<RerouteMethodData>,
}

impl Reroute {
    pub fn apply(
        &self,
        version: ApiVersion,
        group: RerouteGroup,
        method: &MethodReference<'_>,
        parents: &BTreeMap<String, Vec<String>>,
    ) -> Option<&RerouteMethodData> {
        find_route(&self.entries, version, group, method, parents)
    }
}

fn find_route<'a>(
    entries: &'a [RerouteMethodData],
    version: ApiVersion,
    group: RerouteGroup,
    method: &MethodReference<'_>,
    parents: &BTreeMap<String, Vec<String>>,
) -> Option<&'a RerouteMethodData> {
    let ancestors = ClassTraverser::new(&method.owner, parents);
    let count = if method.kind == Invocation::Static {
        1
    } else {
        usize::MAX
    };
    for owner in ancestors.take(count) {
        if let Some(route) = entries.iter().find(|route| {
            route.group == group
                && route.source_owner == owner
                && route.source_name == method.name
                && route.source_descriptor == method.descriptor
        }) {
            return route.versions.test(version).then_some(route);
        }
    }
    None
}

pub struct FieldRenameData;

impl FieldRenameData {
    fn lookup<'a>(
        owner: &str,
        version: ApiVersion,
        from: Cow<'a, str>,
        key_only: bool,
    ) -> Cow<'a, str> {
        let mut value = from;
        for versioned in [false, true] {
            if let Some(replacement) =
                include_str!("../data/field_renames.tsv")
                    .lines()
                    .find_map(|line| {
                        let parts: Vec<_> = line.split('\t').collect();
                        let [source, limit, key, old, new] = parts.as_slice() else {
                            return None;
                        };
                        if *source != owner
                            || versioned == limit.is_empty()
                            || key_only && *key != "true"
                        {
                            return None;
                        }
                        if versioned
                            && limit
                                .parse::<ApiVersion>()
                                .is_ok_and(|limit| version >= limit)
                        {
                            return None;
                        }
                        if key_only {
                            old.eq_ignore_ascii_case(&value)
                                .then(|| Cow::Owned(new.to_ascii_lowercase()))
                        } else if old.replace('.', "_") == value {
                            Some(Cow::Borrowed(*new))
                        } else {
                            None
                        }
                    })
            {
                value = replacement;
            }
        }
        value
    }
}

pub struct FieldRename;

impl FieldRename {
    pub fn rename<'a>(version: ApiVersion, owner: &str, field: &'a str) -> Cow<'a, str> {
        if owner == "org/bukkit/scoreboard/DisplaySlot" {
            if field.starts_with("SIDEBAR_") && !field.starts_with("SIDEBAR_TEAM_") {
                return Cow::Owned(field.replace("SIDEBAR_", "SIDEBAR_TEAM_"));
            }
            return Cow::Borrowed(field);
        }
        if !include_str!("../data/field_renames.tsv")
            .lines()
            .any(|line| line.split('\t').next() == Some(owner))
        {
            return Cow::Borrowed(field);
        }
        let value =
            FieldRenameData::lookup(owner, version, Cow::Owned(field.to_uppercase()), false);
        if owner == "org/bukkit/attribute/Attribute" {
            Cow::Owned(value.replace('.', "_"))
        } else {
            value
        }
    }

    pub fn rename_key(
        version: ApiVersion,
        owner: &str,
        key: &CraftNamespacedKey,
    ) -> CraftNamespacedKey {
        if key.namespace() != "minecraft" {
            return key.clone();
        }
        let value = FieldRenameData::lookup(owner, version, Cow::Borrowed(key.key()), true);
        CraftNamespacedKey::new("minecraft", &value).unwrap_or_else(|_| key.clone())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Invocation {
    Static,
    Virtual,
    Interface,
    Special,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MethodReference<'a> {
    pub owner: Cow<'a, str>,
    pub name: Cow<'a, str>,
    pub descriptor: Cow<'a, str>,
    pub kind: Invocation,
}

impl<'a> MethodReference<'a> {
    pub fn new(owner: &'a str, name: &'a str, descriptor: &'a str, kind: Invocation) -> Self {
        Self {
            owner: Cow::Borrowed(owner),
            name: Cow::Borrowed(name),
            descriptor: Cow::Borrowed(descriptor),
            kind,
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Rewrite<'a> {
    Call(MethodReference<'a>),
    Bridge(&'static RerouteMethodData),
    CastCall {
        cast: &'static str,
        swap: bool,
        call: MethodReference<'a>,
    },
    CallAndPop(MethodReference<'a>),
    CallThen {
        call: MethodReference<'a>,
        then: MethodReference<'a>,
    },
}

pub struct Commodore;
pub struct MethodRerouting;

impl Commodore {
    pub fn class_name(version: ApiVersion, name: &str) -> &str {
        if version < ApiVersion::Version(1, 21, 0)
            && let Some(replacement) = mapping("ENUM_RENAMES", name)
        {
            return replacement;
        }
        mapping("RENAMES", name).unwrap_or(name)
    }

    pub fn field<'a>(
        version: ApiVersion,
        owner: &str,
        name: &'a str,
    ) -> Result<Cow<'a, str>, LegacyError> {
        let name = FieldRename::rename(version, owner, name);
        if owner == "org/bukkit/Material" {
            if version < ApiVersion::FLATTENING {
                return CraftLegacy::value_of(&name)
                    .map(Cow::Borrowed)
                    .ok_or(LegacyError::UnknownMaterial);
            }
            return Ok(match name.as_ref() {
                "CACTUS_GREEN" => Cow::Borrowed("GREEN_DYE"),
                "DANDELION_YELLOW" => Cow::Borrowed("YELLOW_DYE"),
                "ROSE_RED" => Cow::Borrowed("RED_DYE"),
                "SIGN" => Cow::Borrowed("OAK_SIGN"),
                "WALL_SIGN" => Cow::Borrowed("OAK_WALL_SIGN"),
                "ZOMBIE_PIGMAN_SPAWN_EGG" => Cow::Borrowed("ZOMBIFIED_PIGLIN_SPAWN_EGG"),
                "GRASS_PATH" => Cow::Borrowed("DIRT_PATH"),
                "GRASS" => Cow::Borrowed("SHORT_GRASS"),
                "SCUTE" => Cow::Borrowed("TURTLE_SCUTE"),
                "CHAIN" => Cow::Borrowed("IRON_CHAIN"),
                _ => name,
            });
        }
        if version < ApiVersion::FLATTENING {
            match (owner, name.as_ref()) {
                ("org/bukkit/Art", "BURNINGSKULL") => return Ok(Cow::Borrowed("BURNING_SKULL")),
                ("org/bukkit/Art", "DONKEYKONG") => return Ok(Cow::Borrowed("DONKEY_KONG")),
                ("org/bukkit/DyeColor", "SILVER") => return Ok(Cow::Borrowed("LIGHT_GRAY")),
                _ => {}
            }
        }
        Ok(name)
    }

    pub fn rewrite<'a>(
        version: ApiVersion,
        mut call: MethodReference<'a>,
        parents: &BTreeMap<String, Vec<String>>,
    ) -> Rewrite<'a> {
        if let Some(route) = find_route(routes(), version, RerouteGroup::General, &call, parents) {
            return Rewrite::Bridge(route);
        }
        if let Some(class) = mapping("CLASS_TO_INTERFACE", &call.owner) {
            if call.kind == Invocation::Special {
                call.owner = Cow::Borrowed(class);
            } else if call.kind == Invocation::Virtual {
                call.kind = Invocation::Interface;
            }
        }
        match (
            call.owner.as_ref(),
            call.name.as_ref(),
            call.descriptor.as_ref(),
        ) {
            ("org/bukkit/map/MapView", "getId", "()S") => call.descriptor = Cow::Borrowed("()I"),
            (
                "org/bukkit/Bukkit" | "org/bukkit/Server",
                "getMap",
                "(S)Lorg/bukkit/map/MapView;",
            ) => call.descriptor = Cow::Borrowed("(I)Lorg/bukkit/map/MapView;"),
            (owner, _, desc)
                if owner.starts_with("org/bukkit") && desc.contains("org/bukkit/util/Consumer") =>
            {
                call.descriptor = Cow::Owned(
                    desc.replace("org/bukkit/util/Consumer", "java/util/function/Consumer"),
                );
            }
            (
                "org/bukkit/OfflinePlayer" | "org/bukkit/entity/Player",
                "getPlayerProfile",
                "()Lorg/bukkit/profile/PlayerProfile;",
            ) => {
                call.descriptor = Cow::Borrowed("()Lcom/destroystokyo/paper/profile/PlayerProfile;")
            }
            ("org/bukkit/advancement/Advancement", "getDisplay", desc)
                if desc.ends_with(")Lorg/bukkit/advancement/AdvancementDisplay;") =>
            {
                let cast = "org/bukkit/craftbukkit/advancement/CraftAdvancement";
                call.owner = Cow::Borrowed(cast);
                call.name = Cow::Borrowed("getDisplay0");
                call.kind = Invocation::Virtual;
                return Rewrite::CastCall {
                    cast,
                    swap: false,
                    call,
                };
            }
            (
                "org/bukkit/WorldCreator",
                "keepSpawnLoaded",
                "(Lnet/kyori/adventure/util/TriState;)V",
            ) => {
                call.descriptor =
                    Cow::Borrowed("(Lnet/kyori/adventure/util/TriState;)Lorg/bukkit/WorldCreator;");
                return Rewrite::CallAndPop(call);
            }
            (
                "org/bukkit/inventory/ItemFactory",
                "getSpawnEgg",
                "(Lorg/bukkit/entity/EntityType;)Lorg/bukkit/inventory/ItemStack;",
            ) => {
                let cast = "org/bukkit/craftbukkit/inventory/CraftItemFactory";
                call.owner = Cow::Borrowed(cast);
                call.name = Cow::Borrowed("getSpawnEgg0");
                call.kind = Invocation::Virtual;
                return Rewrite::CastCall {
                    cast,
                    swap: true,
                    call,
                };
            }
            ("org/bukkit/Material", "values" | "ordinal", _)
                if version >= ApiVersion::FLATTENING =>
            {
                call.owner = Cow::Borrowed("org/bukkit/craftbukkit/util/CraftLegacy");
                if call.name == "ordinal" {
                    call.name = Cow::Borrowed("modern_ordinal");
                    call.descriptor = Cow::Borrowed("(Lorg/bukkit/Material;)I");
                    call.kind = Invocation::Static;
                } else {
                    call.name = Cow::Borrowed("modern_values");
                }
            }
            ("org/bukkit/inventory/meta/BookMeta", "pages", desc)
                if version >= ApiVersion::FLATTENING
                    && version < ApiVersion::Version(26, 2, 0)
                    && desc.contains("Lnet/kyori/adventure/inventory/Book;") =>
            {
                call.descriptor = Cow::Owned(desc.replace(
                    "Lnet/kyori/adventure/inventory/Book;",
                    "Lorg/bukkit/inventory/meta/BookMeta;",
                ));
                let then = MethodReference::new(
                    "org/bukkit/inventory/meta/BookMeta",
                    "asBook",
                    "()Lnet/kyori/adventure/inventory/Book;",
                    call.kind,
                );
                return Rewrite::CallThen { call, then };
            }
            _ if version < ApiVersion::FLATTENING => {
                return MethodRerouting::legacy(call, parents, version);
            }
            _ => {}
        }
        Rewrite::Call(call)
    }
}

impl MethodRerouting {
    fn legacy<'a>(
        mut call: MethodReference<'a>,
        parents: &BTreeMap<String, Vec<String>>,
        version: ApiVersion,
    ) -> Rewrite<'a> {
        let evil_owner = "org/bukkit/craftbukkit/legacy/CraftEvil";
        let legacy_owner = "org/bukkit/craftbukkit/legacy/CraftLegacy";
        let special = include_str!("../data/commodore.tsv").lines().any(|line| {
            let mut fields = line.split('\t');
            fields.next() == Some("EVIL")
                && fields.next() == Some(call.owner.as_ref())
                && fields.next() == Some(call.descriptor.as_ref())
                && fields.next() == Some(call.name.as_ref())
        });
        if special
            || call.owner.starts_with("org/bukkit/block/")
                && matches!(
                    (call.name.as_ref(), call.descriptor.as_ref()),
                    ("getTypeId", "()I") | ("setTypeId", "(I)Z")
                )
            || call.owner == "org/bukkit/Particle"
                && call.name == "getDataType"
                && call.descriptor == "()Ljava/lang/Class;"
        {
            if let Some(tail) = call.descriptor.strip_prefix('(') {
                call.descriptor = Cow::Owned(format!("(L{};{tail}", call.owner));
                call.owner = Cow::Borrowed(evil_owner);
                call.kind = Invocation::Static;
            }
        } else {
            match (
                call.owner.as_ref(),
                call.name.as_ref(),
                call.descriptor.as_ref(),
            ) {
                ("org/bukkit/ChunkSnapshot", "getBlockData", "(III)I") => {
                    call.name = Cow::Borrowed("getData")
                }
                ("org/bukkit/DyeColor", "valueOf", "(Ljava/lang/String;)Lorg/bukkit/DyeColor;") => {
                    call.name = Cow::Borrowed("legacyValueOf")
                }
                ("org/bukkit/Material", "getMaterial", "(I)Lorg/bukkit/Material;") => {
                    call.owner = Cow::Borrowed(evil_owner)
                }
                (
                    "org/bukkit/Material",
                    "values" | "valueOf" | "getMaterial" | "matchMaterial",
                    _,
                ) => call.owner = Cow::Borrowed(legacy_owner),
                ("org/bukkit/Material", "ordinal" | "name" | "toString", _) => {
                    call.descriptor = Cow::Borrowed(if call.name == "ordinal" {
                        "(Lorg/bukkit/Material;)I"
                    } else {
                        "(Lorg/bukkit/Material;)Ljava/lang/String;"
                    });
                    call.owner = Cow::Borrowed(legacy_owner);
                    call.kind = Invocation::Static;
                }
                (owner, _, _) if owner.starts_with("org/bukkit") => {
                    if let Some(route) =
                        find_route(routes(), version, RerouteGroup::Material, &call, parents)
                    {
                        return Rewrite::Bridge(route);
                    }
                }
                _ => {}
            }
        }
        Rewrite::Call(call)
    }
}

fn mapping(group: &str, key: &str) -> Option<&'static str> {
    include_str!("../data/commodore.tsv")
        .lines()
        .find_map(|line| {
            let mut fields = line.split('\t');
            (fields.next()? == group && fields.next()? == key)
                .then(|| fields.next())
                .flatten()
        })
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DummyEnum {
    Dummy,
}

pub trait EnumEvil: Eq + Ord + Clone {
    fn enum_name(&self) -> &str;
    fn ordinal(&self) -> usize;
}

#[derive(Clone, Debug)]
pub struct ImposterEnumSet<T: EnumEvil> {
    universe: BTreeMap<usize, T>,
    contents: BTreeMap<usize, T>,
}

impl<T: EnumEvil> ImposterEnumSet<T> {
    pub fn none_of(universe: impl IntoIterator<Item = T>) -> Self {
        Self {
            universe: universe
                .into_iter()
                .map(|entry| (entry.ordinal(), entry))
                .collect(),
            contents: BTreeMap::new(),
        }
    }
    pub fn all_of(universe: impl IntoIterator<Item = T>) -> Self {
        let mut set = Self::none_of(universe);
        set.contents.clone_from(&set.universe);
        set
    }
    pub fn insert(&mut self, entry: T) -> bool {
        if self.universe.get(&entry.ordinal()) != Some(&entry) {
            return false;
        }
        self.contents.insert(entry.ordinal(), entry).is_none()
    }
    pub fn remove(&mut self, entry: &T) -> bool {
        if self.contents.get(&entry.ordinal()) != Some(entry) {
            return false;
        }
        self.contents.remove(&entry.ordinal()).is_some()
    }
    pub fn complement(&self) -> Self {
        Self {
            universe: self.universe.clone(),
            contents: self
                .universe
                .iter()
                .filter(|(index, _)| !self.contents.contains_key(index))
                .map(|(index, entry)| (*index, entry.clone()))
                .collect(),
        }
    }
    pub fn iter(&self) -> impl Iterator<Item = &T> {
        self.contents.values()
    }
}

#[derive(Clone, Debug)]
pub struct ImposterEnumMap<K: EnumEvil, V>(BTreeMap<usize, (K, V)>);

impl<K: EnumEvil, V> Default for ImposterEnumMap<K, V> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<K: EnumEvil, V> ImposterEnumMap<K, V> {
    pub fn insert(&mut self, key: K, value: V) -> Option<V> {
        self.0
            .insert(key.ordinal(), (key, value))
            .map(|(_, value)| value)
    }
    pub fn get(&self, key: &K) -> Option<&V> {
        self.0
            .get(&key.ordinal())
            .filter(|(entry, _)| entry == key)
            .map(|(_, value)| value)
    }
    pub fn remove(&mut self, key: &K) -> Option<V> {
        self.get(key)?;
        self.0.remove(&key.ordinal()).map(|(_, value)| value)
    }
    pub fn iter(&self) -> impl Iterator<Item = (&K, &V)> {
        self.0.values().map(|(key, value)| (key, value))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptors_and_field_version_gates() {
        assert_eq!(routes().len(), 142);
        let parents = BTreeMap::from([(
            "custom/Chunk".into(),
            vec!["org/bukkit/ChunkSnapshot".into()],
        )]);
        let call = MethodReference::new(
            "custom/Chunk",
            "getBlockType",
            "(III)Lorg/bukkit/Material;",
            Invocation::Interface,
        );
        let route = find_route(
            routes(),
            ApiVersion::None,
            RerouteGroup::Material,
            &call,
            &parents,
        )
        .unwrap();
        assert_eq!(
            route.arguments.last().unwrap().argument_type,
            RerouteArgumentType::PluginVersion
        );
        assert_eq!(route.returns.opcode(), Some(176));
        assert_eq!(
            route.bridge_descriptor(),
            "(Lorg/bukkit/ChunkSnapshot;III)Lorg/bukkit/Material;"
        );
        assert_eq!(
            FieldRename::rename(
                ApiVersion::None,
                "org/bukkit/block/banner/PatternType",
                "DIAGONAL_RIGHT"
            ),
            "DIAGONAL_UP_RIGHT"
        );
        assert_eq!(
            FieldRename::rename(
                ApiVersion::CURRENT,
                "org/bukkit/block/banner/PatternType",
                "DIAGONAL_RIGHT"
            ),
            "DIAGONAL_RIGHT"
        );
        assert_eq!(
            Commodore::field(ApiVersion::CURRENT, "org/bukkit/Material", "CHAIN").unwrap(),
            "IRON_CHAIN"
        );
    }
}

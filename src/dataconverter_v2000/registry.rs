use super::{MapTag, Tag, ir::Fields, rules, walkers};

/// Canvas orders subversions within each data version.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct Version {
    pub major: i32,
    pub step: u16,
}

impl Version {
    pub const fn new(major: i32, step: u16) -> Self {
        Self { major, step }
    }

    pub const fn end(major: i32) -> Self {
        Self::new(major, u16::MAX)
    }
}

pub const VERSIONS: &[Version] = &[
    Version::new(2100, 0),
    Version::new(2202, 0),
    Version::new(2209, 0),
    Version::new(2211, 0),
    Version::new(2218, 0),
    Version::new(2501, 0),
    Version::new(2502, 0),
    Version::new(2503, 0),
    Version::new(2505, 0),
    Version::new(2508, 0),
    Version::new(2509, 0),
    Version::new(2511, 0),
    Version::new(2514, 0),
    Version::new(2516, 0),
    Version::new(2518, 0),
    Version::new(2519, 0),
    Version::new(2522, 0),
    Version::new(2523, 0),
    Version::new(2527, 0),
    Version::new(2528, 0),
    Version::new(2529, 0),
    Version::new(2531, 0),
    Version::new(2533, 0),
    Version::new(2535, 0),
    Version::new(2537, 0),
    Version::new(2538, 0),
    Version::new(2550, 0),
    Version::new(2551, 0),
    Version::new(2552, 0),
    Version::new(2553, 0),
    Version::new(2556, 0),
    Version::new(2558, 0),
    Version::new(2568, 0),
    Version::new(2671, 0),
    Version::new(2679, 0),
    Version::new(2680, 0),
    Version::new(2684, 0),
    Version::new(2686, 0),
    Version::new(2688, 0),
    Version::new(2690, 0),
    Version::new(2691, 0),
    Version::new(2693, 0),
    Version::new(2696, 0),
    Version::new(2700, 0),
    Version::new(2701, 0),
    Version::new(2702, 0),
    Version::new(2707, 0),
    Version::new(2710, 0),
    Version::new(2717, 0),
    Version::new(2825, 0),
    Version::new(2831, 0),
    Version::new(2832, 0),
    Version::new(2833, 0),
    Version::new(2838, 0),
    Version::new(2841, 0),
    Version::new(2842, 0),
    Version::new(2843, 0),
    Version::new(2846, 0),
    Version::new(2852, 0),
    Version::new(2967, 0),
    Version::new(2970, 0),
    Version::new(3077, 0),
    Version::new(3078, 0),
    Version::new(3081, 0),
    Version::new(3082, 0),
    Version::new(3083, 0),
    Version::new(3084, 0),
    Version::new(3086, 0),
    Version::new(3087, 0),
    Version::new(3088, 0),
    Version::new(3090, 0),
    Version::new(3093, 0),
    Version::new(3094, 0),
    Version::new(3097, 0),
    Version::new(3108, 0),
    Version::new(3201, 0),
    Version::new(3202, 0),
    Version::new(3203, 0),
    Version::new(3204, 0),
    Version::new(3209, 0),
    Version::new(3214, 0),
    Version::new(3319, 0),
    Version::new(3322, 0),
    Version::new(3325, 0),
    Version::new(3326, 0),
    Version::new(3327, 0),
    Version::new(3328, 0),
    Version::new(3438, 0),
    Version::new(3439, 0),
    Version::new(3440, 0),
    Version::new(3441, 0),
    Version::new(3447, 0),
    Version::new(3448, 0),
    Version::new(3450, 0),
    Version::new(3451, 0),
    Version::new(3459, 0),
];

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum DataTypeId {
    Level,
    LightweightLevel,
    Player,
    Chunk,
    Hotbar,
    Options,
    Structure,
    Stats,
    Advancements,
    PoiChunk,
    EntityChunk,
    TileEntity,
    ItemStack,
    BlockState,
    FlatBlockState,
    EntityName,
    Entity,
    BlockName,
    ItemName,
    UntaggedSpawner,
    StructureFeature,
    Objective,
    Recipe,
    Biome,
    WorldGenSettings,
    GameEventName,
    TextComponent,
    MultiNoiseBiomeSourceParameterList,
    SavedDataMapData,
    SavedDataRaids,
    VillagerTrade,
    SavedDataStructureFeatureIndices,
    SavedDataScoreboard,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ConversionError {
    DepthLimit,
    OldCustomWorld,
}

impl std::fmt::Display for ConversionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::DepthLimit => "data conversion depth limit exceeded",
            Self::OldCustomWorld => "unable to load old custom worlds",
        })
    }
}

impl std::error::Error for ConversionError {}

pub(crate) type Result<T = ()> = std::result::Result<T, ConversionError>;
pub(crate) type Convert = Box<dyn Fn(&mut Tag) -> Result + Send + Sync>;
pub(crate) type Walk = fn(&mut Tag, &mut dyn FnMut(DataTypeId, &mut Tag) -> Result) -> Result;

pub(crate) struct Rule<T> {
    pub version: Version,
    pub kind: DataTypeId,
    pub id: Option<&'static str>,
    pub apply: T,
}

pub struct VersionRegistry {
    pub(crate) converters: Vec<Rule<Convert>>,
    pub(crate) walkers: Vec<Rule<Walk>>,
}

impl Default for VersionRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl VersionRegistry {
    pub fn new() -> Self {
        let mut registry = Self {
            converters: Vec::new(),
            walkers: Vec::new(),
        };
        rules::register(&mut registry);
        registry.converters.sort_by_key(|rule| rule.version);
        registry.walkers.sort_by_key(|rule| rule.version);
        registry
    }

    pub fn versions(&self) -> &'static [Version] {
        VERSIONS
    }

    pub(crate) fn add(
        &mut self,
        major: i32,
        kind: DataTypeId,
        id: Option<&'static str>,
        apply: impl Fn(&mut Tag) -> Result + Send + Sync + 'static,
    ) {
        self.converters.push(Rule {
            version: Version::new(major, 0),
            kind,
            id,
            apply: Box::new(apply),
        });
    }

    pub(crate) fn map(
        &mut self,
        major: i32,
        kind: DataTypeId,
        id: Option<&'static str>,
        apply: impl Fn(&mut MapTag) + Send + Sync + 'static,
    ) {
        self.add(major, kind, id, move |tag| {
            if let Some(map) = tag.as_map_mut() {
                apply(map);
            }
            Ok(())
        });
    }

    pub(crate) fn walker(
        &mut self,
        major: i32,
        kind: DataTypeId,
        id: Option<&'static str>,
        apply: Walk,
    ) {
        self.walkers.push(Rule {
            version: Version::new(major, 0),
            kind,
            id,
            apply,
        });
    }

    pub fn update(&self, kind: DataTypeId, mut tag: Tag, from: i32, to: i32) -> Result<Tag> {
        self.convert(kind, &mut tag, Version::end(from), Version::end(to))?;
        Ok(tag)
    }

    /// Applies converters in the half-open interval `(from, to]`.
    /// As in Canvas, walkers run against the schema at the end of each interval.
    pub fn convert(&self, kind: DataTypeId, tag: &mut Tag, from: Version, to: Version) -> Result {
        if from >= to {
            return Ok(());
        }
        let mut pending = vec![(&*tag, 0)];
        while let Some((tag, depth)) = pending.pop() {
            if depth > 128 {
                return Err(ConversionError::DepthLimit);
            }
            match tag {
                Tag::Compound(map) => pending.extend(map.values().map(|tag| (tag, depth + 1))),
                Tag::List(list) => pending.extend(list.iter().map(|tag| (tag, depth + 1))),
                _ => {}
            }
        }

        let mut start = from;
        for end in [
            Version::end(2730),
            Version::end(2975),
            Version::end(3337),
            to,
        ] {
            if start <= end && end <= to {
                self.run(kind, tag, start, end, 0)?;
                start = end;
            }
            if start == to {
                break;
            }
        }
        Ok(())
    }

    fn run(
        &self,
        kind: DataTypeId,
        tag: &mut Tag,
        from: Version,
        to: Version,
        depth: usize,
    ) -> Result {
        if depth > 128 {
            return Err(ConversionError::DepthLimit);
        }
        let scalar = matches!(
            kind,
            DataTypeId::BlockName
                | DataTypeId::ItemName
                | DataTypeId::EntityName
                | DataTypeId::Biome
        );
        if !scalar {
            walkers::namespace(kind, tag);
        }
        let start = self.converters.partition_point(|rule| rule.version <= from);
        let end = self.converters.partition_point(|rule| rule.version <= to);
        for rule in &self.converters[start..end] {
            if rule.kind == kind && rule.applies_to(tag) {
                if scalar {
                    walkers::namespace(kind, tag);
                }
                if kind == DataTypeId::Objective {
                    walkers::unpack_objective(tag);
                }
                (rule.apply)(tag)?;
                if kind == DataTypeId::Objective {
                    walkers::pack_objective(tag);
                }
            }
        }
        let mut walk = |kind, tag: &mut Tag| self.run(kind, tag, from, to, depth + 1);
        let end = self.walkers.partition_point(|rule| rule.version <= to);
        let active = &self.walkers[..end];
        let structure = active
            .iter()
            .rev()
            .find(|rule| rule.kind == kind && rule.id.is_none())
            .map(|rule| rule.version);
        let identified = active
            .iter()
            .rev()
            .find(|rule| rule.kind == kind && rule.id.is_some() && rule.applies_to(tag))
            .map(|rule| rule.version);
        if kind == DataTypeId::Objective {
            walkers::unpack_objective(tag);
        }
        if structure.is_none() {
            walkers::walk_existing(kind, from, to, tag, &mut walk)?;
        }
        for rule in active {
            if rule.kind == kind
                && if rule.id.is_none() {
                    Some(rule.version) == structure
                } else {
                    Some(rule.version) == identified && rule.applies_to(tag)
                }
            {
                (rule.apply)(tag, &mut walk)?;
            }
        }
        if kind == DataTypeId::Objective {
            walkers::pack_objective(tag);
        }
        Ok(())
    }
}

impl<T> Rule<T> {
    pub(crate) fn applies_to(&self, tag: &Tag) -> bool {
        self.id
            .is_none_or(|id| tag.as_map().and_then(|map| map.str("id")) == Some(id))
    }
}

use super::{
    ConfigError, Node, Result,
    constraints::Constraint,
    mapping::MergeMap,
    serializers::{
        self, Component, Identifier, MOB_CATEGORIES, MapOptions, NbtPath, Registries, RegistryKind,
        ServerboundPacket,
    },
    tree::Map,
    types::{
        ArrowDespawnRate, AutosavePeriod, BooleanOrDefault, DateTimeFormatterOrDefault,
        DespawnRange, DoubleOr, Duration, DurationOrDisabled, IntOr,
    },
};

#[derive(Clone, Copy)]
pub(super) enum Kind {
    Bool,
    Int,
    Float,
    String,
    Component,
    IntOr(bool),
    DoubleOr(bool),
    BoolOr,
    Duration,
    DurationOrDisabled,
    DatePattern,
    Arrow,
    Autosave,
    Engine,
    Choice(&'static [&'static str]),
    Complex(Complex),
}

#[derive(Clone, Copy)]
pub(super) enum Complex {
    PacketLimit,
    PacketOverrides,
    Oversized,
    Obfuscation,
    ModelOverrides,
    BlockList,
    NbtPaths,
    SpawnCounts,
    DespawnRanges,
    DespawnTimes,
    ItemRates,
    DoorDifficulty,
    EntityLimits,
    TickTable,
    FeatureSeeds,
}

pub(super) struct Field {
    path: &'static str,
    kind: Kind,
    default: fn() -> Node,
    min: Option<f64>,
    negative_to_empty: bool,
}

impl Field {
    pub const fn new(path: &'static str, kind: Kind, default: fn() -> Node) -> Self {
        Self {
            path,
            kind,
            default,
            min: None,
            negative_to_empty: false,
        }
    }

    pub const fn min(mut self, min: f64) -> Self {
        self.min = Some(min);
        self
    }

    pub const fn negative_to_empty(mut self) -> Self {
        self.negative_to_empty = true;
        self
    }

    fn scalar(&self, value: &Node) -> Result<Node> {
        let invalid = |kind| ConfigError::new(format!("Expected {kind}"));
        let below = self.negative_to_empty;
        let converted = match self.kind {
            Kind::Bool => Node::Bool(value.as_bool().ok_or_else(|| invalid("a boolean"))?),
            Kind::Int => int(value)?,
            Kind::Float => double(value)?,
            Kind::String => Node::String(text(value)?),
            Kind::Component => Node::String(Component::parse(value)?.0),
            Kind::IntOr(false) => IntOr::<false>::parse(value, below)?.to_node(),
            Kind::IntOr(true) => IntOr::<true>::parse(value, below)?.to_node(),
            Kind::DoubleOr(false) => DoubleOr::<false>::parse(value, below)?.to_node(),
            Kind::DoubleOr(true) => DoubleOr::<true>::parse(value, below)?.to_node(),
            Kind::BoolOr => BooleanOrDefault::parse(value)?.to_node(),
            Kind::Duration => Duration::from_node(value)?.value().into(),
            Kind::DurationOrDisabled => DurationOrDisabled::parse(value)?.to_node(),
            Kind::DatePattern => DateTimeFormatterOrDefault::parse(value)?.to_node(),
            Kind::Arrow => ArrowDespawnRate::parse(value)?.to_node(),
            Kind::Autosave => AutosavePeriod::parse(value)?.to_node(),
            Kind::Engine => serializers::engine_mode(value)?.id().into(),
            Kind::Choice(choices) => serializers::enum_value(&text(value)?, choices)?.into(),
            Kind::Complex(_) => return Err(invalid("a scalar field")),
        };
        if let Some(min) = self.min {
            Constraint::Min(min).validate(converted.as_f64())?;
        }
        Ok(converted)
    }
}

pub(super) fn defaults(fields: &[Field]) -> Node {
    let mut result = Node::map();
    for field in fields {
        result.set(
            &field.path.split('.').collect::<Vec<_>>(),
            (field.default)(),
        );
    }
    result
}

pub(super) struct Mapped {
    pub values: Node,
    pub document: Node,
    pub warnings: Vec<ConfigError>,
}

pub(super) fn apply(
    fields: &[Field],
    source: &Node,
    registries: &Registries,
    refresh: bool,
) -> Result<Mapped> {
    if source.as_map().is_none() {
        return Err(ConfigError::new("Expected a configuration map at the root"));
    }
    let mut values = Node::map();
    let mut document = source.clone();
    let mut warnings = Vec::new();
    for field in fields {
        let path = field.path.split('.').collect::<Vec<_>>();
        let mut parent = source;
        for (index, key) in path.iter().take(path.len() - 1).enumerate() {
            let Some(next) = parent.get(&[key]) else {
                break;
            };
            if next.as_map().is_none() {
                return Err(
                    ConfigError::new("Expected a configuration section").at(&path[..=index])
                );
            }
            parent = next;
        }
        let fallback = (field.default)();
        let value = if let Some(raw) = source.get(&path) {
            match field.kind {
                Kind::Complex(kind) => {
                    let decoded =
                        decode(kind, raw, fallback, registries).map_err(|e| e.at(&path))?;
                    warnings.extend(decoded.warnings.into_iter().map(|e| e.at(&path)));
                    if refresh {
                        let mut backing = raw.clone();
                        if let Some((options, map)) = decoded.writeback {
                            options.write(&mut backing, map);
                        } else {
                            backing = decoded.value.clone();
                        }
                        document.set(&path, backing);
                    }
                    decoded.value
                }
                Kind::Choice(_) => match field.scalar(raw) {
                    Ok(value) => value,
                    Err(error) => {
                        warnings.push(error.at(&path));
                        fallback
                    }
                },
                _ => field.scalar(raw).map_err(|e| e.at(&path))?,
            }
        } else {
            fallback
        };
        if refresh && (!matches!(field.kind, Kind::Complex(_)) || source.get(&path).is_none()) {
            document.set(&path, value.clone());
        }
        values.set(&path, value);
    }
    Ok(Mapped {
        values,
        document,
        warnings,
    })
}

struct Decoded {
    value: Node,
    warnings: Vec<ConfigError>,
    writeback: Option<(MapOptions, serializers::DecodedMap)>,
}

fn decode(kind: Complex, node: &Node, fallback: Node, registries: &Registries) -> Result<Decoded> {
    use Complex::*;
    let plain = |value| {
        Ok(Decoded {
            value,
            warnings: Vec::new(),
            writeback: None,
        })
    };
    let registry =
        |kind, omit: bool, key: &str| registries.resolve(kind, key).map(|id| id.serialize(omit));
    let entity = |key: &str| registry(RegistryKind::EntityType, true, key);
    match kind {
        BlockList | NbtPaths => {
            let list = node
                .as_list()
                .ok_or_else(|| ConfigError::new("Expected a list"))?;
            let mut decoded = Vec::with_capacity(list.len());
            for (index, value) in list.iter().enumerate() {
                let value = text(value)
                    .and_then(|value| match kind {
                        BlockList => registry(RegistryKind::Block, true, &value),
                        _ => value
                            .parse::<NbtPath>()
                            .map(|path| path.as_str().to_owned()),
                    })
                    .map_err(|error| error.at(&[&index.to_string()]))?;
                decoded.push(Node::String(value));
            }
            return plain(Node::List(decoded));
        }
        PacketLimit => return plain(packet_limit(node)?),
        Oversized => {
            return plain(map([(
                "dont-sanitize",
                components(node, "dont-sanitize", registries)?,
            )]));
        }
        Obfuscation => return plain(obfuscation_value(node, registries)?),
        TickTable => {
            let decoded = serializers::decode_table(node, entity, |key| Ok(key.to_owned()), int)?;
            return Ok(Decoded {
                value: Node::Map(decoded.entries),
                warnings: decoded.warnings,
                writeback: None,
            });
        }
        _ => {}
    }

    let options = MapOptions {
        throw_exceptions: matches!(kind, DespawnTimes),
        write_key_back: matches!(kind, PacketOverrides),
        ..MapOptions::default()
    };
    let key = |key: &str| -> Result<String> {
        match kind {
            PacketOverrides => ServerboundPacket::parse(key).map(ServerboundPacket::id),
            ModelOverrides => key.parse::<Identifier>().map(|id| id.to_string()),
            SpawnCounts | DespawnRanges => serializers::mob_category(key).map(str::to_owned),
            DespawnTimes | DoorDifficulty | EntityLimits => entity(key),
            ItemRates => registry(RegistryKind::Item, true, key),
            FeatureSeeds => registry(RegistryKind::Feature, false, key),
            _ => Err(ConfigError::new("Expected a map field")),
        }
    };
    let mut decoded = options.decode(node, key, |value| match kind {
        PacketOverrides => packet_limit(value),
        ModelOverrides => obfuscation_value(value, registries),
        SpawnCounts | ItemRates | EntityLimits => int(value),
        DespawnTimes => IntOr::<true>::parse(value, false).map(IntOr::<true>::to_node),
        DespawnRanges => {
            let hard =
                DespawnRange::parse(required(value, "hard")?).map_err(|e| e.at(&["hard"]))?;
            let soft =
                DespawnRange::parse(required(value, "soft")?).map_err(|e| e.at(&["soft"]))?;
            Ok(map([("hard", hard.to_node()), ("soft", soft.to_node())]))
        }
        DoorDifficulty => {
            let list = value
                .as_list()
                .ok_or_else(|| ConfigError::new("Expected a list of difficulty values"))?;
            list.iter()
                .map(|value| {
                    Ok(serializers::enum_value(
                        &text(value)?,
                        &["PEACEFUL", "EASY", "NORMAL", "HARD"],
                    )?
                    .into())
                })
                .collect::<Result<Vec<_>>>()
                .map(Node::List)
        }
        FeatureSeeds => value
            .as_i64()
            .map(Node::Integer)
            .ok_or_else(|| ConfigError::new("Expected a long integer")),
        _ => Err(ConfigError::new("Expected a map field")),
    })?;
    if matches!(kind, SpawnCounts | DespawnRanges | DoorDifficulty) {
        let (merged, rejected) = MergeMap::default().process(
            fallback.as_map().cloned(),
            Some(std::mem::take(&mut decoded.entries)),
        )?;
        decoded.entries = merged.unwrap_or_default();
        decoded.warnings.extend(rejected.into_iter().map(|key| {
            ConfigError::new(format!(
                "The key {key} is not allowed to be added to the field"
            ))
            .at(&[&key])
        }));
    }
    Ok(Decoded {
        value: Node::Map(decoded.entries.clone()),
        warnings: std::mem::take(&mut decoded.warnings),
        writeback: Some((options, decoded)),
    })
}

fn required<'a>(node: &'a Node, key: &str) -> Result<&'a Node> {
    node.get(&[key])
        .ok_or_else(|| ConfigError::new("Expected a required setting").at(&[key]))
}

fn text(node: &Node) -> Result<String> {
    node.scalar_text()
        .ok_or_else(|| ConfigError::new("Expected a scalar string"))
}

fn int(node: &Node) -> Result<Node> {
    node.as_i32()
        .map(Node::from)
        .ok_or_else(|| ConfigError::new("Expected a 32-bit integer"))
}

fn double(node: &Node) -> Result<Node> {
    node.as_f64()
        .map(Node::Float)
        .ok_or_else(|| ConfigError::new("Expected a double"))
}

fn packet_limit(node: &Node) -> Result<Node> {
    let interval = double(required(node, "interval")?).map_err(|e| e.at(&["interval"]))?;
    let rate =
        double(required(node, "max-packet-rate")?).map_err(|e| e.at(&["max-packet-rate"]))?;
    let action = node.get(&["action"]).and_then(Node::scalar_text);
    let action = action
        .as_deref()
        .and_then(|value| serializers::enum_value(value, &["KICK", "DROP"]).ok())
        .unwrap_or("KICK");
    Ok(map([
        ("interval", interval),
        ("max-packet-rate", rate),
        ("action", action.into()),
    ]))
}

fn components(node: &Node, key: &str, registries: &Registries) -> Result<Node> {
    let Some(list) = node.get(&[key]) else {
        return Ok(strings(&[]));
    };
    list.as_list()
        .ok_or_else(|| ConfigError::new("Expected a list").at(&[key]))?
        .iter()
        .map(|node| {
            let key = text(node)?;
            registries
                .resolve(RegistryKind::DataComponentType, &key)
                .map(|id| {
                    let text = id.to_string();
                    (text.clone(), Node::String(text))
                })
        })
        .collect::<Result<std::collections::BTreeMap<String, Node>>>()
        .map(|set| Node::List(set.into_values().collect()))
}

fn obfuscation_value(node: &Node, registries: &Registries) -> Result<Node> {
    let sanitize = required(node, "sanitize-count")?
        .as_bool()
        .ok_or_else(|| ConfigError::new("Expected a boolean").at(&["sanitize-count"]))?;
    Ok(map([
        ("sanitize-count", Node::Bool(sanitize)),
        (
            "dont-obfuscate",
            components(node, "dont-obfuscate", registries)?,
        ),
        (
            "also-obfuscate",
            components(node, "also-obfuscate", registries)?,
        ),
    ]))
}

pub(super) fn strings(values: &[&str]) -> Node {
    Node::List(values.iter().map(|value| Node::from(*value)).collect())
}

pub(super) fn map<const N: usize>(values: [(&str, Node); N]) -> Node {
    Node::Map(
        values
            .into_iter()
            .map(|(key, value)| (key.to_owned(), value))
            .collect::<Map>(),
    )
}

pub(super) fn packet(interval: f64, rate: f64, action: &str) -> Node {
    map([
        ("interval", Node::Float(interval)),
        ("max-packet-rate", Node::Float(rate)),
        ("action", action.into()),
    ])
}

pub(super) fn obfuscation(dont_obfuscate: &str) -> Node {
    map([
        ("sanitize-count", Node::Bool(true)),
        ("dont-obfuscate", strings(&[dont_obfuscate])),
        ("also-obfuscate", strings(&[])),
    ])
}

pub(super) fn spawn_counts() -> Node {
    Node::Map(
        MOB_CATEGORIES
            .iter()
            .filter(|category| **category != "misc")
            .map(|category| (category.to_string(), (-1).into()))
            .collect(),
    )
}

pub(super) fn despawn_ranges() -> Node {
    Node::Map(
        MOB_CATEGORIES
            .iter()
            .map(|category| {
                (
                    category.to_string(),
                    map([("hard", "default".into()), ("soft", "default".into())]),
                )
            })
            .collect(),
    )
}

pub(super) fn door_difficulty() -> Node {
    map([
        ("zombie", strings(&["HARD"])),
        ("husk", strings(&["HARD"])),
        ("zombie_villager", strings(&["HARD"])),
        ("zombified_piglin", strings(&["HARD"])),
        ("vindicator", strings(&["NORMAL", "HARD"])),
    ])
}

pub(super) fn entity_limits() -> Node {
    Node::Map(
        [
            "experience_orb",
            "snowball",
            "ender_pearl",
            "arrow",
            "fireball",
            "small_fireball",
        ]
        .into_iter()
        .map(|key| (key.to_owned(), (-1).into()))
        .collect(),
    )
}

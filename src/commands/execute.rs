//! The position contexts of ExecuteCommand. Keep coordinates relative until
//! the source has been transformed by each redirect in order.
pub use super::fill::BlockPosition;
pub use super::spawnpoint::Location;
use super::{
    Command, CommandError, CommandSet, DispatchError, UNKNOWN, block, coordinates, data::Selector,
    give::target_name, stopwatch_id, summon,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Context {
    As(String),
    At(String),
    In(String),
    Positioned(Position),
    PositionedAs(String),
    Rotated(Rotation),
    RotatedAs(String),
    Align([bool; 3]),
    Anchored(Anchor),
    Facing(Facing),
    On(Relation),
    PositionedOver(Heightmap),
    Summon(String),
    Store(Store),
    Check { unless: bool, condition: Condition },
}

pub(crate) fn summon_entity(
    id: &str,
    registry: &crate::registry::RegistrySnapshot,
) -> Result<super::SummonEntity, CommandError> {
    match summon::parse(id, [0.; 3], registry)? {
        Command::Summon { entity, .. } => Ok(entity),
        _ => unreachable!(),
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Store {
    pub(crate) result: bool,
    pub(crate) target: StoreTarget,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum StoreTarget {
    Score(Score),
    BossBar { id: String, max: bool },
    Data {
        accessor: super::data::Accessor,
        path: String,
        number: StoreNumber,
        scale: f64,
    },
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum StoreNumber {
    Byte,
    Short,
    Int,
    Long,
    Float,
    Double,
}

impl StoreNumber {
    pub(crate) const NAMES: &[&str] = &["byte", "short", "int", "long", "float", "double"];

    pub(crate) fn tag(self, value: i32, scale: f64) -> crate::nbt::Tag {
        use crate::nbt::Tag;
        let scaled = f64::from(value) * scale;
        match self {
            Self::Byte => Tag::Byte(scaled as i32 as i8),
            Self::Short => Tag::Short(scaled as i32 as i16),
            Self::Int => Tag::Int(scaled as i32),
            Self::Long => Tag::Long(scaled as i64),
            Self::Float => Tag::Float((scaled as f32).to_bits()),
            Self::Double => Tag::Double(scaled.to_bits()),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Destination {
    Entity(String),
    Position {
        values: [f64; 3],
        relative: [bool; 3],
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum Run {
    Teleport {
        target: Option<String>,
        destination: Destination,
    },
    SpawnPoint(Option<String>, Location),
    Clone(Box<super::CloneBlocks<BlockPosition>>),
    Fill(Box<super::Fill<BlockPosition>>),
    FillBiome(Box<super::FillBiome<BlockPosition>>),
    Place(Box<super::Place<BlockPosition>>),
    ForceLoad(super::ForceLoad),
    SetWorldSpawn(Location),
    Command {
        input: String,
        parsed: Box<Command>,
    },
    Test,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Execute {
    pub contexts: Vec<Context>,
    pub run: Run,
    pub origin: [f64; 3],
}

pub(crate) const MAX_DEPTH: usize = 16;
const MAX_STEPS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    Eyes,
    Feet,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Relation {
    Attacker,
    Controller,
    Leasher,
    Origin,
    Owner,
    Passengers,
    Target,
    Vehicle,
}

pub(super) const RELATIONS: &[(&str, Relation)] = &[
    ("attacker", Relation::Attacker),
    ("controller", Relation::Controller),
    ("leasher", Relation::Leasher),
    ("origin", Relation::Origin),
    ("owner", Relation::Owner),
    ("passengers", Relation::Passengers),
    ("target", Relation::Target),
    ("vehicle", Relation::Vehicle),
];

#[derive(Clone, Debug, PartialEq)]
pub enum Position {
    World {
        values: [f64; 3],
        relative: [bool; 3],
    },
    Local([f64; 3]),
}

impl Position {
    fn parse(input: &str) -> Result<(Self, &str), CommandError> {
        if input.starts_with('^') {
            let (point, tail) = summon::local(input)?;
            Ok((Self::Local(point), tail))
        } else {
            let (values, tail) = coordinates(input, [0.; 3], false)?;
            let mut fields = input.split(' ');
            let relative =
                std::array::from_fn(|_| fields.next().is_some_and(|s| s.starts_with('~')));
            Ok((Self::World { values, relative }, tail))
        }
    }

    pub(crate) fn resolve(&self, origin: [f64; 3], rotation: [f32; 2], eyes: f64) -> [f64; 3] {
        match self {
            Self::World { values, relative } => std::array::from_fn(|i| {
                if relative[i] {
                    origin[i] + values[i]
                } else {
                    values[i]
                }
            }),
            Self::Local(point) => {
                let mut origin = origin;
                origin[1] += eyes;
                summon::local_position(origin, rotation, *point)
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Rotation {
    values: [f32; 2],
    relative: [bool; 2],
}

impl Rotation {
    fn parse(args: &mut &str) -> Result<Self, CommandError> {
        let mut rotation = Self {
            values: [0.; 2],
            relative: [false; 2],
        };
        for i in 0..2 {
            let raw = word(args);
            let number = raw.strip_prefix('~').unwrap_or(raw);
            rotation.relative[i] = raw.starts_with('~');
            if number.is_empty() && rotation.relative[i] {
                continue;
            }
            rotation.values[i] = number
                .parse::<f32>()
                .ok()
                .filter(|n| n.is_finite() && number.chars().all(super::numeric))
                .ok_or(CommandError("Expected yaw and pitch"))?;
        }
        Ok(rotation)
    }

    pub(crate) fn resolve(&self, source: [f32; 2]) -> [f32; 2] {
        std::array::from_fn(|i| self.values[i] + if self.relative[i] { source[i] } else { 0. })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum Facing {
    Position(Position),
    Entity(String, Anchor),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Score {
    pub holder: String,
    pub objective: String,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ScoreCheck {
    Compare(String, Score),
    Matches(i32, i32),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Condition {
    Entity(String),
    Dimension(String),
    Stopwatch(String, Option<f64>, Option<f64>),
    Score(Score, ScoreCheck),
    Block(BlockPosition, BlockTest),
    Loaded(BlockPosition),
    Biome(BlockPosition, BiomeTest),
    Predicate(String),
    Items(ItemsTest),
}

/// Heightmaps accepted by `positioned over`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heightmap {
    WorldSurface,
    MotionBlocking,
    MotionBlockingNoLeaves,
    OceanFloor,
}

impl Heightmap {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::WorldSurface => "WORLD_SURFACE",
            Self::MotionBlocking => "MOTION_BLOCKING",
            Self::MotionBlockingNoLeaves => "MOTION_BLOCKING_NO_LEAVES",
            Self::OceanFloor => "OCEAN_FLOOR",
        }
    }

    fn parse(raw: &str) -> Result<Self, CommandError> {
        Ok(match raw {
            "world_surface" => Self::WorldSurface,
            "motion_blocking" => Self::MotionBlocking,
            "motion_blocking_no_leaves" => Self::MotionBlockingNoLeaves,
            "ocean_floor" => Self::OceanFloor,
            _ => return Err(UNKNOWN),
        })
    }
}

/// A biome ID, or the resolved members of a biome tag.
#[derive(Clone, Debug, PartialEq)]
pub struct BiomeTest {
    pub(crate) name: Option<String>,
    pub(crate) ids: Vec<u32>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemsTarget {
    Entity(String),
    Block(BlockPosition),
}

/// `if items`: any selected slot holding a stack that matches `item`. `None`
/// is the `*` wildcard and a leading `#` names an item tag.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemsTest {
    pub(crate) target: ItemsTarget,
    pub(crate) slots: super::item::Slots,
    pub(crate) item: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct BlockTest {
    pub(crate) name: Option<String>,
    pub(crate) ids: Vec<u32>,
    pub(crate) properties: Vec<(String, String)>,
    pub(crate) data: Option<crate::nbt::Compound>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum TeleportDestination {
    Entity(String),
    Position(Position, Option<Rotation>, Option<Facing>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Teleport {
    pub target: Option<String>,
    pub destination: TeleportDestination,
}

fn word<'a>(args: &mut &'a str) -> &'a str {
    let (value, rest) = args.split_once(' ').unwrap_or((*args, ""));
    *args = rest.trim_start_matches(' ');
    value
}

pub(super) fn target_prefix(args: &str, multiple: bool) -> Result<(&str, &str), CommandError> {
    let mut tail = args;
    Selector::read_entities(&mut tail, multiple).map_err(|_| UNKNOWN)?;
    let end = args.len() - tail.len();
    Ok((args[..end].trim_end_matches(' '), tail))
}

fn target(args: &mut &str, multiple: bool) -> Result<String, CommandError> {
    let (target, tail) = target_prefix(args, multiple)?;
    *args = tail;
    Ok(target.to_owned())
}

fn anchor(raw: &str) -> Result<Anchor, CommandError> {
    match raw {
        "eyes" => Ok(Anchor::Eyes),
        "feet" => Ok(Anchor::Feet),
        _ => Err(UNKNOWN),
    }
}

fn positioned(args: &mut &str) -> Result<Position, CommandError> {
    let (position, tail) = Position::parse(args)?;
    *args = tail.trim_start_matches(' ');
    Ok(position)
}

fn facing(args: &mut &str, teleport: bool) -> Result<Facing, CommandError> {
    if let Some(rest) = args.strip_prefix("entity ") {
        *args = rest;
        let entity = target(args, !teleport)?;
        let at = if teleport && args.is_empty() {
            Anchor::Feet
        } else {
            anchor(word(args))?
        };
        Ok(Facing::Entity(entity, at))
    } else {
        positioned(args).map(Facing::Position)
    }
}

fn score(args: &mut &str) -> Result<Score, CommandError> {
    let holder = if args.starts_with('@') {
        target(args, false)?
    } else {
        word(args).to_owned()
    };
    let objective = word(args).to_owned();
    if holder.is_empty() || objective.is_empty() {
        return Err(UNKNOWN);
    }
    Ok(Score { holder, objective })
}

fn store(args: &mut &str) -> Result<Store, CommandError> {
    use super::data::Accessor;
    let result = match word(args) {
        "result" => true,
        "success" => false,
        _ => return Err(UNKNOWN),
    };
    let target = match word(args) {
        "score" => {
            let holder = if args.starts_with('@') {
                target(args, true)?
            } else {
                word(args).to_owned()
            };
            let objective = word(args).to_owned();
            if holder.is_empty() || objective.is_empty() {
                return Err(UNKNOWN);
            }
            StoreTarget::Score(Score { holder, objective })
        }
        "bossbar" => {
            let id = stopwatch_id(word(args)).ok_or(UNKNOWN)?;
            let max = match word(args) {
                "max" => true,
                "value" => false,
                _ => return Err(UNKNOWN),
            };
            StoreTarget::BossBar { id, max }
        }
        kind @ ("storage" | "block" | "entity") => {
            let accessor = match kind {
                "storage" => Accessor::Storage(crate::play::LocalServer::command_storage_id(word(args)).ok_or(UNKNOWN)?),
                "block" => Accessor::Block(block_position(args)?),
                _ => Accessor::Entity(Selector::read(args).map_err(|_| UNKNOWN)?),
            };
            let tail = super::data::path_tail(args).ok_or(UNKNOWN)?;
            let path = args[..args.len() - tail.len()].trim_end().to_owned();
            if path.is_empty() {
                return Err(UNKNOWN);
            }
            *args = tail;
            let number = match word(args) {
                "byte" => StoreNumber::Byte,
                "short" => StoreNumber::Short,
                "int" => StoreNumber::Int,
                "long" => StoreNumber::Long,
                "float" => StoreNumber::Float,
                "double" => StoreNumber::Double,
                _ => return Err(UNKNOWN),
            };
            let raw = word(args);
            let scale = raw
                .parse::<f64>()
                .ok()
                .filter(|n| n.is_finite() && raw.chars().all(super::numeric))
                .ok_or(UNKNOWN)?;
            StoreTarget::Data { accessor, path, number, scale }
        }
        _ => return Err(UNKNOWN),
    };
    Ok(Store { result, target })
}

fn condition(
    args: &mut &str,
    registry: &super::RegistrySnapshot,
) -> Result<Condition, CommandError> {
    Ok(match word(args) {
        "entity" => Condition::Entity(target(args, true)?),
        "dimension" => Condition::Dimension(stopwatch_id(word(args)).ok_or(UNKNOWN)?),
        "stopwatch" => {
            let id = stopwatch_id(word(args)).ok_or(UNKNOWN)?;
            let raw = word(args);
            let bound = |value: &str| -> Result<Option<f64>, CommandError> {
                if value.is_empty() {
                    return Ok(None);
                }
                value.parse::<f64>().ok()
                    .filter(|n| n.is_finite() && value.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'-')))
                    .map(Some).ok_or(UNKNOWN)
            };
            let (min, max) = if let Some((min, max)) = raw.split_once("..") {
                (bound(min)?, bound(max)?)
            } else {
                let value = bound(raw)?;
                (value, value)
            };
            if (min.is_none() && max.is_none()) || min.zip(max).is_some_and(|(min, max)| min > max) {
                return Err(UNKNOWN);
            }
            Condition::Stopwatch(id, min, max)
        }
        "score" => {
            let left = score(args)?;
            let comparison = match word(args) {
                "matches" => {
                    let (lo, hi) = Selector::integer_interval(word(args)).map_err(|_| UNKNOWN)?;
                    ScoreCheck::Matches(lo, hi)
                }
                op @ ("<" | "<=" | "=" | ">=" | ">") => {
                    ScoreCheck::Compare(op.into(), score(args)?)
                }
                _ => return Err(UNKNOWN),
            };
            Condition::Score(left, comparison)
        }
        "block" => {
            let (pos, tail) = BlockPosition::parse(args)?;
            let (raw, data, tail) = block::input(tail)?;
            *args = tail;
            let (name, properties) = raw.split_once('[').map_or((raw, ""), |(name, props)| {
                (name, props.trim_end_matches(']'))
            });
            let (name, ids) = if let Some(tag) = name.strip_prefix('#') {
                (
                    None,
                    registry
                        .tag_ids("minecraft:block", &block::qualified(tag))
                        .ok()
                        .flatten()
                        .ok_or(CommandError("Unknown block tag"))?,
                )
            } else {
                block::parse(raw, registry)?;
                (Some(block::qualified(name)), Vec::new())
            };
            let properties = properties
                .trim()
                .split_terminator(',')
                .map(|entry| {
                    let (key, value) = entry.split_once('=').ok_or(UNKNOWN)?;
                    Ok((
                        block::unquote(key).to_owned(),
                        block::unquote(value).to_owned(),
                    ))
                })
                .collect::<Result<_, CommandError>>()?;
            Condition::Block(
                pos,
                BlockTest {
                    name,
                    ids,
                    properties,
                    data,
                },
            )
        }
        "loaded" => Condition::Loaded(block_position(args)?),
        "biome" => {
            let position = block_position(args)?;
            let raw = word(args);
            if raw.is_empty() {
                return Err(UNKNOWN);
            }
            let test = if let Some(tag) = raw.strip_prefix('#') {
                BiomeTest {
                    name: None,
                    ids: registry
                        .tag_ids(super::locate::BIOME, &block::qualified(tag))
                        .ok()
                        .flatten()
                        .ok_or(CommandError("Unknown biome tag"))?,
                }
            } else {
                let name = block::qualified(raw);
                registry
                    .id(super::locate::BIOME, &name)
                    .ok_or(CommandError("Unknown biome"))?;
                BiomeTest {
                    name: Some(name),
                    ids: Vec::new(),
                }
            };
            Condition::Biome(position, test)
        }
        "predicate" => {
            let raw = word(args);
            if raw.is_empty() {
                return Err(UNKNOWN);
            }
            let id = stopwatch_id(raw).ok_or(UNKNOWN)?;
            Condition::Predicate(id)
        }
        "items" => {
            let target = match word(args) {
                "entity" => ItemsTarget::Entity(target(args, true)?),
                "block" => ItemsTarget::Block(block_position(args)?),
                _ => return Err(UNKNOWN),
            };
            let slots = super::item::Slots::parse(word(args))?;
            let raw = word(args);
            if raw.is_empty() || raw.contains('[') {
                return Err(UNKNOWN);
            }
            Condition::Items(ItemsTest {
                target,
                slots,
                item: super::clear::predicate(raw, registry)?,
            })
        }
        _ => return Err(UNKNOWN),
    })
}

fn block_position(args: &mut &str) -> Result<BlockPosition, CommandError> {
    let (position, tail) = BlockPosition::parse(args)?;
    *args = tail.trim_start_matches(' ');
    Ok(position)
}

pub(super) fn parse<'a>(
    commands: CommandSet,
    mut args: &'a str,
    origin: [f64; 3],
    registry: &super::RegistrySnapshot,
    depth: usize,
) -> Result<Command, DispatchError<'a>> {
    let mut contexts = Vec::new();
    let run = loop {
        if args.is_empty() && matches!(contexts.last(), Some(Context::Check { .. })) {
            break Run::Test;
        }
        if let Some(nested) = args.strip_prefix("run ") {
            let parsed = commands.parse_bounded(nested, [0.; 3].into(), registry, depth + 1)?;
            break Run::Command {
                input: nested.to_owned(),
                parsed: Box::new(parsed),
            };
        }
        let context = context_prefix(&mut args, registry)?;
        if contexts.len() == MAX_STEPS {
            return Err(CommandError("Too many execute modifiers").into());
        }
        contexts.push(context);
    };
    Ok(Command::Execute(Execute {
        contexts,
        run,
        origin,
    }))
}

pub(super) fn context_prefix(
    args: &mut &str,
    registry: &super::RegistrySnapshot,
) -> Result<Context, CommandError> {
    Ok(match word(args) {
        "store" => Context::Store(store(args)?),
        "as" => Context::As(target(args, true)?),
        "at" => Context::At(target(args, true)?),
        "in" => Context::In(stopwatch_id(word(args)).ok_or(UNKNOWN)?),
        "positioned" => {
            if let Some(rest) = args.strip_prefix("as ") {
                *args = rest;
                Context::PositionedAs(target(args, true)?)
            } else if let Some(rest) = args.strip_prefix("over ") {
                *args = rest;
                Context::PositionedOver(Heightmap::parse(word(args))?)
            } else {
                Context::Positioned(positioned(args)?)
            }
        }
        "rotated" => {
            if let Some(rest) = args.strip_prefix("as ") {
                *args = rest;
                Context::RotatedAs(target(args, true)?)
            } else {
                Context::Rotated(Rotation::parse(args)?)
            }
        }
        "align" => {
            let mut axes = [false; 3];
            let raw = word(args);
            if raw.is_empty() {
                return Err(UNKNOWN);
            }
            for axis in raw.bytes() {
                if !(b'x'..=b'z').contains(&axis)
                    || std::mem::replace(&mut axes[usize::from(axis - b'x')], true)
                {
                    return Err(UNKNOWN);
                }
            }
            Context::Align(axes)
        }
        "summon" => Context::Summon(super::summon_entity(word(args), registry).ok_or(UNKNOWN)?),
        "anchored" => Context::Anchored(anchor(word(args))?),
        "facing" => Context::Facing(facing(args, false)?),
        "on" => {
            let name = word(args);
            Context::On(
                RELATIONS
                    .iter()
                    .find_map(|(key, relation)| (*key == name).then_some(*relation))
                    .ok_or(UNKNOWN)?,
            )
        }
        op @ ("if" | "unless") => Context::Check {
            unless: op == "unless",
            condition: condition(args, registry)?,
        },
        _ => return Err(UNKNOWN),
    })
}

fn legacy_teleport(args: &str) -> Result<Run, CommandError> {
    let (target, destination) = match args.split(' ').count() {
        1 | 3 => (None, args),
        2 | 4 => {
            let (first, rest) = args.split_once(' ').ok_or(UNKNOWN)?;
            if !target_name(first) {
                return Err(UNKNOWN);
            }
            (Some(first.to_owned()), rest)
        }
        _ => return Err(UNKNOWN),
    };
    let destination = if target_name(destination) {
        Destination::Entity(destination.to_owned())
    } else {
        let (values, tail) = coordinates(destination, [0.; 3], false)?;
        if !tail.is_empty() {
            return Err(UNKNOWN);
        }
        let mut parts = destination.split(' ');
        let relative = std::array::from_fn(|_| parts.next().is_some_and(|s| s.starts_with('~')));
        Destination::Position { values, relative }
    };
    Ok(Run::Teleport {
        target,
        destination,
    })
}

pub(super) fn teleport(args: &str, origin: [f64; 3]) -> Result<Command, CommandError> {
    // Keep the simple destinations available to callers of the original command API.
    if let Ok(Run::Teleport {
        target,
        destination,
    }) = legacy_teleport(args)
    {
        match destination {
            Destination::Entity(destination) => {
                return Ok(Command::TeleportTo {
                    target,
                    destination,
                });
            }
            Destination::Position { values, relative }
                if target.as_deref().is_none_or(|s| s == "@s") =>
            {
                return Ok(Command::Teleport(std::array::from_fn(|i| {
                    if relative[i] {
                        origin[i] + values[i]
                    } else {
                        values[i]
                    }
                })));
            }
            destination @ Destination::Position { .. } => {
                return Ok(Command::Execute(Execute {
                    contexts: Vec::new(),
                    run: Run::Teleport {
                        target,
                        destination,
                    },
                    origin,
                }));
            }
        }
    }
    let (target, mut tail) = if Position::parse(args).is_ok() {
        (None, args)
    } else {
        let mut tail = args;
        let first = target(&mut tail, true)?;
        if tail.is_empty() {
            let mut check = args;
            let destination = target(&mut check, false)?;
            return Ok(Command::TeleportTargets(Teleport {
                target: None,
                destination: TeleportDestination::Entity(destination),
            }));
        }
        (Some(first), tail)
    };
    let destination = if let Ok(position) = positioned(&mut tail) {
        if let Some(rest) = tail.strip_prefix("facing ") {
            tail = rest;
            TeleportDestination::Position(position, None, Some(facing(&mut tail, true)?))
        } else {
            let rotation = if tail.is_empty() {
                None
            } else {
                Some(Rotation::parse(&mut tail)?)
            };
            TeleportDestination::Position(position, rotation, None)
        }
    } else {
        let (entity, rest) = target_prefix(tail, false)?;
        tail = rest;
        TeleportDestination::Entity(entity.to_owned())
    };
    if !tail.is_empty() {
        return Err(UNKNOWN);
    }
    Ok(Command::TeleportTargets(Teleport {
        target,
        destination,
    }))
}

impl Teleport {
    pub(crate) fn uses_selector(&self) -> bool {
        self.target.as_deref().is_some_and(|s| s.starts_with('@'))
            || matches!(&self.destination,
                TeleportDestination::Entity(s) | TeleportDestination::Position(_, _, Some(Facing::Entity(s, _)))
                if s.starts_with('@'))
    }
}

impl Execute {
    pub(crate) fn uses_selector(&self) -> bool {
        self.contexts.iter().any(|ctx| match ctx {
            Context::As(s) | Context::At(s) | Context::PositionedAs(s) | Context::RotatedAs(s)
            | Context::Facing(Facing::Entity(s, _)) | Context::Check { condition: Condition::Entity(s), .. } => s.starts_with('@'),
            Context::Store(Store { target: StoreTarget::Score(score), .. }) => score.holder.starts_with('@'),
            Context::Store(Store { target: StoreTarget::Data { accessor: super::data::Accessor::Entity(selector), .. }, .. }) => matches!(selector, Selector::SelfPlayer | Selector::Search(_)),
            Context::Check { condition: Condition::Score(left, right), .. } => {
                left.holder.starts_with('@') || matches!(right, ScoreCheck::Compare(_, score) if score.holder.starts_with('@'))
            }
            _ => false,
        }) || matches!(&self.run, Run::Command { input, parsed } if parsed.uses_selector(input) || parsed.has_context_selector())
    }
}

impl Command {
    pub(crate) fn has_context_selector(&self) -> bool {
        match self {
            Self::Execute(command) => command.uses_selector(),
            Self::TeleportTargets(command) => command.uses_selector(),
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::CommandKind;

    #[test]
    fn parses_context_chain_and_general_command() {
        let registry = crate::registry::terrain_registry(&["minecraft:stone"]);
        let command = CommandSet::all().parse(
            r#"execute as @e[type=pig, name="Pork Chop"] at @s in the_nether positioned ~ ~1 ~ align xz rotated ~90 0 anchored eyes facing entity @a feet if block ~ ~-1 ~ stone unless entity @e[type=pig,distance=..2] if score @s points >= #minimum points if dimension the_nether run scoreboard players add @s points 1"#,
            [0.; 3], &registry,
        ).unwrap();
        let Command::Execute(command) = command else {
            panic!("{command:?}")
        };
        assert!(matches!(
            command.contexts.as_slice(),
            [
                Context::As(_),
                Context::At(_),
                Context::In(_),
                Context::Positioned(_),
                Context::Align([true, false, true]),
                Context::Rotated(_),
                Context::Anchored(Anchor::Eyes),
                Context::Facing(Facing::Entity(_, Anchor::Feet)),
                Context::Check {
                    condition: Condition::Block(..),
                    unless: false
                },
                Context::Check {
                    condition: Condition::Entity(_),
                    unless: true
                },
                Context::Check {
                    condition: Condition::Score(_, ScoreCheck::Compare(..)),
                    unless: false
                },
                Context::Check {
                    condition: Condition::Dimension(_),
                    unless: false
                }
            ]
        ));
        assert!(matches!(command.run, Run::Command { parsed, .. }
            if matches!(*parsed, Command::Scoreboard(crate::commands::ScoreboardCommand::AddScore(..)))));
    }

    #[test]
    fn recognizes_relation_redirects_and_terminal_conditions() {
        let registry = crate::registry::terrain_registry(&[]);
        for &(name, relation) in RELATIONS {
            let text = format!(
                "execute positioned as @a rotated as @e[type=pig] on {name} if score fake points matches ..10"
            );
            let Command::Execute(command) =
                CommandSet::all().parse(&text, [0.; 3], &registry).unwrap()
            else {
                panic!("expected execute")
            };
            assert!(matches!(command.contexts.as_slice(), [
                Context::PositionedAs(_), Context::RotatedAs(_), Context::On(want),
                Context::Check { condition: Condition::Score(_, ScoreCheck::Matches(i32::MIN, 10)), .. },
            ] if *want == relation));
            assert_eq!(command.run, Run::Test);
        }
    }

    #[test]
    fn limits_nested_parsing_and_respects_nested_root_permissions() {
        let registry = crate::registry::terrain_registry(&[]);
        let commands = CommandSet::only(&[CommandKind::Execute, CommandKind::Say]);
        assert!(
            commands
                .parse("execute run say hello", [0.; 3], &registry)
                .is_ok()
        );
        for input in [
            "execute run stop".to_owned(),
            "execute align xx run say hello".to_owned(),
            "execute if score @a obj matches 1 run say hello".to_owned(),
            "execute if score self obj matches 2..1".to_owned(),
            format!("{}say hello", "execute run ".repeat(MAX_DEPTH)),
            format!("execute {}run say hello", "as @s ".repeat(MAX_STEPS + 1)),
        ] {
            assert!(
                commands.parse(&input, [0.; 3], &registry).is_err(),
                "{input}"
            );
        }
        let long = format!("execute run say {}", "x".repeat(32_484));
        assert_eq!(long.len(), 32_500);
        assert!(commands.parse(&long, [0.; 3], &registry).is_ok());
        assert!(commands.parse(&(long + "x"), [0.; 3], &registry).is_err());
    }

    fn parse_execute(input: &str) -> Result<Execute, String> {
        let registry = crate::registry::terrain_registry(&[]);
        match CommandSet::all().parse(input, [0.; 3], &registry) {
            Ok(Command::Execute(command)) => Ok(command),
            Ok(other) => Err(format!("not an execute command: {other:?}")),
            Err(error) => Err(error.to_string()),
        }
    }

    #[test]
    fn parses_loaded_and_predicate_conditions() {
        for (word, unless) in [("if", false), ("unless", true)] {
            let command = parse_execute(&format!("execute {word} loaded ~ ~ ~")).unwrap();
            assert!(matches!(
                command.contexts.as_slice(),
                [Context::Check { unless: u, condition: Condition::Loaded(_) }] if *u == unless
            ));
            assert_eq!(command.run, Run::Test);
            let command =
                parse_execute(&format!("execute {word} predicate demo:night run say hi")).unwrap();
            assert!(matches!(
                command.contexts.as_slice(),
                [Context::Check { condition: Condition::Predicate(id), .. }]
                    if id == "demo:night"
            ));
            assert!(matches!(command.run, Run::Command { .. }));
        }
        let command = parse_execute("execute if predicate night").unwrap();
        assert!(matches!(
            command.contexts.as_slice(),
            [Context::Check { condition: Condition::Predicate(id), .. }]
                if id == "minecraft:night"
        ));
        for input in [
            "execute if loaded",
            "execute if loaded ~ ~",
            "execute if predicate",
            "execute if predicate Bad:Id",
            "execute if predicate demo:night extra",
        ] {
            assert!(parse_execute(input).is_err(), "{input}");
        }
    }

    #[test]
    fn biome_conditions_keep_the_execute_continuation() {
        let registry =
            super::super::RegistrySnapshot::load(crate::registry::VANILLA_SNAPSHOT).unwrap();
        for (biome, unless) in [
            ("minecraft:plains", false),
            ("#minecraft:is_overworld", true),
        ] {
            let branch = if unless { "unless" } else { "if" };
            let prefix = format!("execute {branch} biome ~ ~ ~ {biome}");
            for suffix in [
                "",
                " run say plains",
                " positioned ~ ~1 ~ if loaded ~ ~ ~ run say plains",
            ] {
                let input = format!("{prefix}{suffix}");
                let Command::Execute(command) =
                    CommandSet::all().parse(&input, [0.; 3], &registry).unwrap()
                else {
                    panic!("expected execute");
                };
                assert!(matches!(
                    command.contexts.first(),
                    Some(Context::Check { unless: actual, condition: Condition::Biome(..) })
                        if *actual == unless
                ));
                assert_eq!(
                    command.contexts.len(),
                    if suffix.starts_with(" positioned") {
                        3
                    } else {
                        1
                    }
                );
                if suffix.is_empty() {
                    assert_eq!(command.run, Run::Test);
                } else {
                    assert!(matches!(command.run, Run::Command { parsed, .. }
                        if *parsed == Command::Say("plains".into())));
                }
            }
        }
    }

    #[test]
    fn rejects_unknown_biomes_and_summon_entities() {
        for input in [
            "execute if biome ~ ~ ~ minecraft:not_a_biome",
            "execute unless biome ~ ~ ~ #minecraft:not_a_tag",
            "execute if biome ~ ~ ~",
            "execute summon minecraft:not_an_entity run say hi",
            "execute summon",
        ] {
            assert!(parse_execute(input).is_err(), "{input}");
        }
    }

    #[test]
    fn parses_item_slot_checks() {
        let command = parse_execute("execute if items entity @s container.0 *").unwrap();
        let [
            Context::Check {
                unless: false,
                condition: Condition::Items(test),
            },
        ] = command.contexts.as_slice()
        else {
            panic!("expected an items check")
        };
        assert_eq!(test.target, ItemsTarget::Entity("@s".into()));
        assert_eq!(test.slots.ids, [0]);
        assert_eq!(test.item, None);
        let command = parse_execute("execute unless items block 1 2 3 container.* *").unwrap();
        let [
            Context::Check {
                unless: true,
                condition: Condition::Items(test),
            },
        ] = command.contexts.as_slice()
        else {
            panic!("expected an items check")
        };
        assert!(matches!(test.target, ItemsTarget::Block(_)));
        assert_eq!(test.slots.ids.len(), 54);
        for input in [
            "execute if items",
            "execute if items entity @s",
            "execute if items entity @s container.0",
            "execute if items block ~ ~ ~ container.0",
            "execute if items entity @s not.a.slot *",
            "execute if items entity @s container.0 * extra",
            "execute if items world @s container.0 *",
        ] {
            assert!(parse_execute(input).is_err(), "{input}");
        }
    }

    #[test]
    fn parses_positioned_over_heightmaps() {
        for (name, map) in [
            ("world_surface", Heightmap::WorldSurface),
            ("motion_blocking", Heightmap::MotionBlocking),
            (
                "motion_blocking_no_leaves",
                Heightmap::MotionBlockingNoLeaves,
            ),
            ("ocean_floor", Heightmap::OceanFloor),
        ] {
            let command =
                parse_execute(&format!("execute positioned over {name} run say hi")).unwrap();
            assert_eq!(command.contexts, [Context::PositionedOver(map)]);
        }
        assert_eq!(Heightmap::MotionBlocking.name(), "MOTION_BLOCKING");
        assert_eq!(Heightmap::OceanFloor.name(), "OCEAN_FLOOR");
        for input in [
            "execute positioned over run say hi",
            "execute positioned over world_surface_wg run say hi",
            "execute positioned over bogus run say hi",
        ] {
            assert!(parse_execute(input).is_err(), "{input}");
        }
        // Plain coordinates still parse alongside the `over` form.
        let command = parse_execute("execute positioned 1 2 3 run say hi").unwrap();
        assert!(matches!(
            command.contexts.as_slice(),
            [Context::Positioned(_)]
        ));
    }

    #[test]
    fn parses_multi_target_teleports_with_orientation() {
        let registry = crate::registry::terrain_registry(&[]);
        let commands = CommandSet::all();
        let parse = |args: &str| commands.parse(args, [0.; 3], &registry).unwrap();
        for alias in ["tp", "teleport"] {
            let input = format!("{alias} @e[type=pig] 0 64 0 ~90 -30");
            let Command::TeleportTargets(Teleport {
                target: Some(target),
                destination: TeleportDestination::Position(pos, Some(rot), None),
            }) = parse(&input)
            else {
                panic!("expected target positions")
            };
            assert_eq!(target, "@e[type=pig]");
            assert_eq!(pos.resolve([10.; 3], [0.; 2], 0.), [0.5, 64., 0.5]);
            assert_eq!(rot.resolve([10., 5.]), [100., -30.]);
        }
        assert!(matches!(
            parse("tp @a ~ ~ ~ facing entity @e[type=pig,limit=1] eyes"),
            Command::TeleportTargets(Teleport {
                destination: TeleportDestination::Position(
                    _,
                    None,
                    Some(Facing::Entity(_, Anchor::Eyes))
                ),
                ..
            })
        ));
        assert!(matches!(
            parse("tp @p ^ ^ ^2 facing ~ ~1 ~"),
            Command::TeleportTargets(Teleport {
                destination: TeleportDestination::Position(
                    Position::Local(_),
                    None,
                    Some(Facing::Position(_))
                ),
                ..
            })
        ));
        assert!(matches!(parse("tp @a @p"),
            Command::TeleportTargets(Teleport { destination: TeleportDestination::Entity(target), .. }) if target == "@p"));
        assert!(
            commands
                .parse("tp @a @e[type=pig]", [0.; 3], &registry)
                .is_err()
        );
    }
}

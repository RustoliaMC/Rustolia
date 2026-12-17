//! The position contexts of ExecuteCommand. Keep coordinates relative until
//! the source has been transformed by each redirect in order.
pub use super::fill::BlockPosition;
pub use super::spawnpoint::Location;
use super::{
    Command, CommandError, CommandKind, CommandSet, DispatchError, UNKNOWN, block, coordinates,
    data::Selector, give::target_name, spawnpoint, stopwatch_id, summon,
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
    Check { unless: bool, condition: Condition },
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
    Score(Score, ScoreCheck),
    Block(BlockPosition, BlockTest),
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

fn condition(
    args: &mut &str,
    registry: &super::RegistrySnapshot,
) -> Result<Condition, CommandError> {
    Ok(match word(args) {
        "entity" => Condition::Entity(target(args, true)?),
        "dimension" => Condition::Dimension(stopwatch_id(word(args)).ok_or(UNKNOWN)?),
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
        _ => return Err(UNKNOWN),
    })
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
            let nested = nested.strip_prefix("minecraft:").unwrap_or(nested);
            let parsed = commands.parse_bounded(nested, [0.; 3], registry, depth + 1)?;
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
        "as" => Context::As(target(args, true)?),
        "at" => Context::At(target(args, true)?),
        "in" => Context::In(stopwatch_id(word(args)).ok_or(UNKNOWN)?),
        "positioned" => {
            if let Some(rest) = args.strip_prefix("as ") {
                *args = rest;
                Context::PositionedAs(target(args, true)?)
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

pub(crate) fn legacy_run(
    commands: CommandSet,
    input: &str,
    registry: &super::RegistrySnapshot,
) -> Result<Run, CommandError> {
    let (root, tail) = input.split_once(' ').unwrap_or((input, ""));
    Ok(match commands.root_kind(root) {
        Some(CommandKind::Teleport) => legacy_teleport(tail)?,
        Some(CommandKind::Clone) => {
            Run::Clone(Box::new(super::CloneBlocks::parse(tail, registry)?))
        }
        Some(CommandKind::Fill) => Run::Fill(Box::new(super::fill::parse(tail, registry)?)),
        Some(CommandKind::Place) => Run::Place(Box::new(super::place::parse(tail)?)),
        Some(CommandKind::FillBiome) => {
            Run::FillBiome(Box::new(super::fillbiome::parse(tail, registry)?))
        }
        Some(CommandKind::ForceLoad) => Run::ForceLoad(super::forceload::parse(tail)?),
        Some(CommandKind::SpawnPoint) => {
            let (target, position) = spawnpoint::personal(tail)?;
            Run::SpawnPoint(target, position)
        }
        Some(CommandKind::SetWorldSpawn) => {
            Run::SetWorldSpawn(Location::parse((!tail.is_empty()).then_some(tail))?)
        }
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

//! The position contexts of ExecuteCommand. Keep coordinates relative until
//! the source has been transformed by each redirect in order.
pub use super::fill::BlockPosition;
pub use super::spawnpoint::Location;
use super::{
    Command, CommandError, CommandKind, CommandSet, UNKNOWN, coordinates, give::target_name,
    spawnpoint, stopwatch_id,
};

#[derive(Clone, Debug, PartialEq)]
pub enum Context {
    As(String),
    At(String),
    In(String),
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
}

#[derive(Clone, Debug, PartialEq)]
pub struct Execute {
    pub contexts: Vec<Context>,
    pub run: Run,
    pub origin: [f64; 3],
}

pub(super) fn parse(
    commands: CommandSet,
    mut args: &str,
    origin: [f64; 3],
    registry: &super::RegistrySnapshot,
) -> Result<Command, CommandError> {
    let mut contexts = Vec::new();
    loop {
        let (step, rest) = args.split_once(' ').ok_or(UNKNOWN)?;
        let (value, tail) = rest.split_once(' ').unwrap_or((rest, ""));
        match step {
            "as" if target_name(value) => contexts.push(Context::As(value.to_owned())),
            "at" if target_name(value) => contexts.push(Context::At(value.to_owned())),
            "in" if !value.is_empty() => {
                contexts.push(Context::In(stopwatch_id(value).ok_or(UNKNOWN)?))
            }
            "run" => {
                let run = match commands.root_kind(value) {
                    Some(CommandKind::Teleport) => return teleport(tail, origin, contexts),
                    Some(CommandKind::Clone) => {
                        Run::Clone(Box::new(super::CloneBlocks::parse(tail, registry)?))
                    }
                    Some(CommandKind::Fill) => {
                        Run::Fill(Box::new(super::fill::parse(tail, registry)?))
                    }
                    Some(CommandKind::Place) => Run::Place(Box::new(super::place::parse(tail)?)),
                    Some(CommandKind::FillBiome) => {
                        Run::FillBiome(Box::new(super::fillbiome::parse(tail, registry)?))
                    }
                    Some(CommandKind::ForceLoad) => Run::ForceLoad(super::forceload::parse(tail)?),
                    Some(CommandKind::SpawnPoint) => {
                        let (target, location) = spawnpoint::personal(tail)?;
                        Run::SpawnPoint(target, location)
                    }
                    Some(CommandKind::SetWorldSpawn) => {
                        Run::SetWorldSpawn(Location::parse((!tail.is_empty()).then_some(tail))?)
                    }
                    _ => return Err(UNKNOWN),
                };
                return Ok(Command::Execute(Execute {
                    contexts,
                    run,
                    origin,
                }));
            }
            _ => return Err(UNKNOWN),
        }
        args = tail;
    }
}

pub(super) fn teleport(
    args: &str,
    origin: [f64; 3],
    contexts: Vec<Context>,
) -> Result<Command, CommandError> {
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
    Ok(Command::Execute(Execute {
        contexts,
        run: Run::Teleport {
            target,
            destination,
        },
        origin,
    }))
}

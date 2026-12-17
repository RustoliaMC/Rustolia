//! Execute redirects change the source used to resolve coordinates. They
//! never transfer the source player's permissions to a named player.
use super::{PlayerLocation, Roster, World, allowed, mailbox, team};
use crate::commands::execute::{Context, Destination, Execute, Run};
use crate::level::BuiltinDimension;
use mailbox::Action;
use team::{Reply, argument_error, string};

#[derive(Clone)]
struct Entity {
    name: String,
    level: BuiltinDimension,
    pose: PlayerLocation,
}

pub(in crate::play) enum Resolved {
    Teleport(String, Action),
    Spawn(BuiltinDimension, super::spawnpoint::Change),
    Clone(BuiltinDimension, Box<crate::commands::CloneBlocks>),
    Fill(BuiltinDimension, crate::commands::Fill),
    FillBiome(BuiltinDimension, crate::commands::FillBiome),
    Place(BuiltinDimension, crate::commands::Place),
    ForceLoad(BuiltinDimension, [f64; 3], crate::commands::ForceLoad),
}

pub(in crate::play) fn resolve(
    world: &World,
    roster: &Roster,
    sender: Option<(&str, PlayerLocation)>,
    command: Execute,
) -> Result<Resolved, Reply> {
    let rotation = sender.map_or([0.; 2], |(_, pose)| pose.rotation);
    resolve_source(world, roster, sender, rotation, command)
}

pub(in crate::play) fn resolve_rotated(
    world: &World,
    roster: &Roster,
    rotation: [f32; 2],
    command: Execute,
) -> Result<Resolved, Reply> {
    resolve_source(world, roster, None, rotation, command)
}

fn resolve_source(
    world: &World,
    roster: &Roster,
    sender: Option<(&str, PlayerLocation)>,
    mut rotation: [f32; 2],
    command: Execute,
) -> Result<Resolved, Reply> {
    let mut level = world.dimension();
    let mut origin = command.origin;
    let mut actor = sender.map(|(name, pose)| Entity {
        name: name.to_owned(),
        level,
        pose,
    });
    let lookup = |name: &str, actor: Option<&Entity>| {
        if name == "@s" {
            return actor.cloned().ok_or_else(mailbox::missing_entity);
        }
        if let Some((sender, pose)) = sender
            && name.eq_ignore_ascii_case(sender)
        {
            return Ok(Entity {
                name: sender.to_owned(),
                level: world.dimension(),
                pose,
            });
        }
        // The entity snapshot and its dimension are read on the same owner.
        let Some(Action::Teleport(Some(name), level, pose)) = roster.teleport_destination(name)
        else {
            return Err(mailbox::missing_entity());
        };
        Ok(Entity { name, level, pose })
    };
    for step in command.contexts {
        match step {
            Context::As(name) => actor = Some(lookup(&name, actor.as_ref())?),
            Context::At(name) => {
                let entity = lookup(&name, actor.as_ref())?;
                origin = entity.pose.pos;
                rotation = entity.pose.rotation;
                level = entity.level;
            }
            Context::In(id) => {
                let Some(next) = world
                    .login_dimensions()
                    .iter()
                    .copied()
                    .find(|dim| dim.id() == id)
                else {
                    return Err(argument_error(
                        "argument.dimension.invalid",
                        vec![string(&id)],
                        format!("Unknown dimension '{id}'"),
                    ));
                };
                let scale = level.coordinate_scale() / next.coordinate_scale();
                origin[0] *= scale;
                origin[2] *= scale;
                level = next;
            }
        }
    }

    let (target, destination) = match command.run {
        Run::Teleport {
            target,
            destination,
        } => (target, destination),
        Run::Clone(request) => {
            let resolved = request
                .resolve(origin)
                .map_err(|error| team::failure(error.to_string()))?;
            return Ok(Resolved::Clone(level, Box::new(resolved)));
        }
        Run::Fill(request) => {
            let request = request
                .resolve(origin)
                .map_err(|error| team::failure(error.to_string()))?;
            return Ok(Resolved::Fill(level, request));
        }
        Run::Place(request) => {
            let request = request
                .resolve(origin)
                .map_err(|error| team::failure(error.to_string()))?;
            return Ok(Resolved::Place(level, request));
        }
        Run::FillBiome(request) => {
            let request = request
                .resolve(origin)
                .map_err(|error| team::failure(error.to_string()))?;
            return Ok(Resolved::FillBiome(level, request));
        }
        Run::ForceLoad(request) => return Ok(Resolved::ForceLoad(level, origin, request)),
        Run::SpawnPoint(target, location) => {
            let target = match target.as_deref() {
                Some("@s") => actor
                    .as_ref()
                    .ok_or_else(mailbox::missing_player)?
                    .name
                    .clone(),
                Some(name) => name.to_owned(),
                None => actor
                    .as_ref()
                    .ok_or_else(|| {
                        argument_error(
                            "permissions.requires.player",
                            vec![],
                            "A player is required to run this command here".into(),
                        )
                    })?
                    .name
                    .clone(),
            };
            let (pos, angles) = location
                .resolve(origin)
                .map_err(|error| team::failure(error.to_string()))?;
            return Ok(Resolved::Spawn(
                level,
                super::spawnpoint::Change::Personal(Some(target), pos, angles.resolve(rotation)),
            ));
        }
        Run::SetWorldSpawn(location) => {
            let (pos, angles) = location
                .resolve(origin)
                .map_err(|error| team::failure(error.to_string()))?;
            return Ok(Resolved::Spawn(
                level,
                super::spawnpoint::Change::World(pos, angles.resolve(rotation)),
            ));
        }
    };

    let target = match target {
        Some(name) if name != "@s" => name,
        Some(_) => actor
            .as_ref()
            .ok_or_else(mailbox::missing_entity)?
            .name
            .clone(),
        None => actor
            .as_ref()
            .ok_or_else(|| {
                argument_error(
                    "permissions.requires.entity",
                    vec![],
                    "An entity is required to run this command here".into(),
                )
            })?
            .name
            .clone(),
    };
    let action = match destination {
        Destination::Entity(name) => {
            let entity = lookup(&name, actor.as_ref())?;
            Action::Teleport(Some(entity.name), entity.level, entity.pose)
        }
        Destination::Position {
            mut values,
            relative,
        } => {
            for axis in 0..3 {
                if relative[axis] {
                    values[axis] += origin[axis];
                }
            }
            if !allowed(values) {
                return Err(argument_error(
                    "commands.teleport.invalidPosition",
                    vec![],
                    "Invalid position for teleport".into(),
                ));
            }
            // TeleportCommand passes the victim's angles with both relative
            // rotation flags when rotation is omitted. Folia's async path
            // supplies the resulting zero deltas as absolute angles.
            Action::Teleport(
                None,
                level,
                PlayerLocation {
                    pos: values,
                    rotation: [0.; 2],
                },
            )
        }
    };
    Ok(Resolved::Teleport(target, action))
}

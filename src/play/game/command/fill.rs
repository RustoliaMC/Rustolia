//! Command source, actual source and destination can be three dimensions.
//! The game rule and feedback settings belong to the command source.
use super::{Session, team};
use crate::commands::{CloneBlocks, Fill, FillBiome};
use crate::level::BuiltinDimension;
use crate::nbt::Tag;
use crate::play::{
    dimensions::Worlds,
    world::{FillError, World},
};
use std::io;
use team::{Reply, argument_error, count, failure, translated};

pub(super) fn player(
    level: BuiltinDimension,
    request: Fill,
    session: &mut Session<'_>,
) -> io::Result<()> {
    let Some(world) = session.resolve_world(level.id()) else {
        return session.message("Fill dimension is not mounted");
    };
    let reply = run(world, request);
    session.flush()?;
    session.command_reply(reply)
}

pub(super) fn player_biome(
    level: BuiltinDimension,
    request: FillBiome,
    session: &mut Session<'_>,
) -> io::Result<()> {
    let Some(world) = session.resolve_world(level.id()) else {
        return session.message("Fill dimension is not mounted");
    };
    let reply = biome(world, request);
    session.flush()?;
    session.command_reply(reply)
}

pub(in crate::play) fn biome(world: &World, request: FillBiome) -> Reply {
    let (min, max) = request.bounds();
    match world.fill_biomes(request) {
        Ok(0) => argument_error(
            "commands.fillbiome.no_changes",
            vec![],
            "No biome entries were changed".into(),
        ),
        Ok(n) => {
            let positions = min
                .into_iter()
                .chain(max)
                .map(|v| team::Arg(Tag::Int(v), v.to_string()));
            translated(
                "commands.fillbiome.success.count",
                "%s biome entry/entries set between %s, %s, %s and %s, %s, %s",
                std::iter::once(count(n)).chain(positions),
            )
        }
        Err(FillError::Limit(limit, volume)) => argument_error(
            "commands.fillbiome.toobig",
            vec![Tag::Int(limit), Tag::Long(volume as i64)],
            format!(
                "Too many blocks in the specified volume (maximum {limit}, but specified {volume})"
            ),
        ),
        Err(FillError::Protected) => failure("This operation requires writable terrain"),
        Err(error) => feedback(Err(error), false),
    }
}

pub(super) fn clone_player(
    level: BuiltinDimension,
    request: CloneBlocks,
    session: &mut Session<'_>,
) -> io::Result<()> {
    let Some(world) = session.resolve_world(level.id()) else {
        return session.message("Clone dimension is not mounted");
    };
    let reply = clone_blocks(world, session.worlds, request);
    session.flush()?;
    session.command_reply(reply)
}

pub(in crate::play) fn run(world: &World, request: Fill) -> Reply {
    feedback(world.fill(request), false)
}

pub(in crate::play) fn clone_blocks(
    world: &World,
    worlds: Option<&Worlds>,
    request: CloneBlocks,
) -> Reply {
    let resolve = |id: Option<&str>| match id {
        None => Ok(world),
        Some(id) if id == world.dimension().id() => Ok(world),
        Some(id) => worlds
            .and_then(|all| all.levels.iter().find(|m| m.world.dimension().id() == id))
            .map(|mounted| mounted.world.as_ref())
            .ok_or_else(|| {
                argument_error(
                    "argument.dimension.invalid",
                    vec![team::string(id)],
                    format!("Unknown dimension '{id}'"),
                )
            }),
    };
    let source = match resolve(request.source.as_deref()) {
        Ok(w) => w,
        Err(err) => return err,
    };
    let target = match resolve(request.target.as_deref()) {
        Ok(w) => w,
        Err(err) => return err,
    };
    feedback(world.clone_blocks(source, target, request), true)
}

pub(super) fn feedback(result: Result<usize, FillError>, clone: bool) -> Reply {
    match result {
        Ok(0) if clone => argument_error(
            "commands.clone.failed",
            vec![],
            "No blocks were cloned".into(),
        ),
        Ok(0) => argument_error(
            "commands.fill.failed",
            vec![],
            "No blocks were filled".into(),
        ),
        Ok(n) if clone => translated(
            "commands.clone.success",
            "Successfully cloned %s block(s)",
            [count(n)],
        )
        .with_value(n as i32),
        Ok(n) => translated(
            "commands.fill.success",
            "Successfully filled %s block(s)",
            [count(n)],
        )
        .with_value(n as i32),
        Err(FillError::Bounds) => argument_error(
            "argument.pos.outofworld",
            vec![],
            "That position is out of this world!".into(),
        ),
        Err(FillError::Unloaded) => argument_error(
            "argument.pos.unloaded",
            vec![],
            "That position is not loaded".into(),
        ),
        Err(FillError::Overlap) => argument_error(
            "commands.clone.overlap",
            vec![],
            "The source and destination areas cannot overlap".into(),
        ),
        Err(FillError::Limit(limit, volume)) => argument_error(
            if clone {
                "commands.clone.toobig"
            } else {
                "commands.fill.toobig"
            },
            vec![Tag::Int(limit), Tag::Long(volume as i64)],
            format!(
                "Too many blocks in the specified area (maximum {limit}, but specified {volume})"
            ),
        ),
        Err(FillError::Protected) => failure("This operation requires writable terrain"),
        Err(FillError::Busy) => {
            failure("The selected terrain changed during the command. Try again")
        }
        Err(FillError::MoveWorld) => {
            failure("Moving blocks requires a single region in one dimension")
        }
        Err(FillError::Failure(error)) => failure(error.to_string()),
    }
}

pub(super) fn player_place(
    level: BuiltinDimension,
    request: crate::commands::Place,
    session: &mut Session<'_>,
) -> io::Result<()> {
    let Some(world) = session.resolve_world(level.id()) else {
        return session.message("Place dimension is not mounted");
    };
    let reply = place(world, request);
    session.flush()?;
    session.command_reply(reply)
}

pub(in crate::play) fn place(world: &World, request: crate::commands::Place) -> Reply {
    let branch = request.kind.branch();
    let (subject, action, pattern) = match branch {
        "feature" => (
            "feature with type",
            "place feature",
            "Placed \"%s\" at %s, %s, %s",
        ),
        "structure" => (
            "structure with type",
            "place structure",
            "Generated structure \"%s\" at %s, %s, %s",
        ),
        "jigsaw" => (
            "template pool with type",
            "generate jigsaw",
            "Generated jigsaw at %s, %s, %s",
        ),
        _ => (
            "template with ID",
            "place template",
            "Loaded template \"%s\" at %s, %s, %s",
        ),
    };
    let Ok(names) = crate::terrain::place::names(branch) else {
        return failure("Placement data is unavailable");
    };
    if names.binary_search(&request.id).is_err() {
        return argument_error(
            &format!("commands.place.{branch}.invalid"),
            vec![team::string(&request.id)],
            format!("There is no {subject} \"{}\"", request.id),
        );
    }
    match world.place(&request) {
        Ok(true) => {
            let id = (branch != "jigsaw").then(|| team::Arg(team::string(&request.id), request.id));
            let pos = request.pos.map(|v| team::Arg(Tag::Int(v), v.to_string()));
            translated(
                &format!("commands.place.{branch}.success"),
                pattern,
                id.into_iter().chain(pos),
            )
        }
        Ok(false) => argument_error(
            &format!("commands.place.{branch}.failed"),
            vec![],
            format!("Failed to {action}"),
        ),
        Err(error) => feedback(Err(error), false),
    }
}

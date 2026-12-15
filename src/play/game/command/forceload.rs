//! ForceLoadCommand. Positions are block coordinates, while membership
//! and all feedback use chunk coordinates in the command source's world.
use super::{Session, team};
use crate::commands::ForceLoad;
use crate::level::BuiltinDimension;
use crate::play::{
    dimensions::Worlds,
    world::{FORCELOAD_MAX_AREA, Force},
};
use crate::region::ChunkPos;
use std::io;
use team::{Arg, Reply, count, failure, string, translated};

fn label(text: impl Into<String>) -> Arg {
    let text = text.into();
    Arg(string(&text), text)
}

fn chunk(pos: ChunkPos) -> String {
    format!("[{}, {}]", pos.x, pos.z)
}

fn operation(request: ForceLoad, origin: [f64; 3]) -> Result<Force, Reply> {
    Ok(match request {
        ForceLoad::List => Force::List,
        ForceLoad::Clear => Force::Clear,
        ForceLoad::Query(column) => {
            let [x, z] = column.resolve(origin);
            Force::Query(ChunkPos::new(x >> 4, z >> 4))
        }
        ForceLoad::Change { from, to, add } => {
            let [x, z] = from.resolve(origin);
            let [u, v] = to.resolve(origin);
            if [x, z, u, v]
                .into_iter()
                .any(|n| !(-30_000_000..30_000_000).contains(&n))
            {
                return Err(failure("That position is out of this world!"));
            }
            let min = ChunkPos::new(x.min(u) >> 4, z.min(v) >> 4);
            let max = ChunkPos::new(x.max(u) >> 4, z.max(v) >> 4);
            let area = u64::from(max.x.abs_diff(min.x) + 1) * u64::from(max.z.abs_diff(min.z) + 1);
            if area > FORCELOAD_MAX_AREA {
                return Err(failure(format!(
                    "Too many chunks in the specified area (maximum {FORCELOAD_MAX_AREA}, but specified {area})"
                )));
            }
            Force::Change { min, max, add }
        }
    })
}

pub(super) fn player(
    level: BuiltinDimension,
    origin: [f64; 3],
    request: ForceLoad,
    session: &mut Session<'_>,
) -> io::Result<()> {
    let Some(worlds) = session.worlds else {
        return session.message("Force load dimension is not mounted");
    };
    let reply = run(worlds, level, origin, request);
    session.command_reply(reply)
}

pub(in crate::play) fn run(
    worlds: &Worlds,
    level: BuiltinDimension,
    origin: [f64; 3],
    request: ForceLoad,
) -> Reply {
    let Some(mounted) = worlds.get(level) else {
        return failure("Force load dimension is not mounted");
    };
    let command = match operation(request, origin) {
        Ok(cmd) => cmd,
        Err(reply) => return reply,
    };
    let mut positions = match mounted.world.force_chunks(command) {
        Ok(positions) => positions,
        Err(error) => return failure(error.to_string()),
    };
    let id = level.id();
    let dimension = label(id);
    match command {
        Force::Query(pos) if positions.is_empty() => failure(format!(
            "Chunk at {} in {id} is not marked for force loading",
            chunk(pos)
        )),
        Force::Query(pos) => translated(
            "commands.forceload.query.success",
            "Chunk at %s in %s is marked for force loading",
            [label(chunk(pos)), dimension],
        ),
        Force::Clear => translated(
            "commands.forceload.removed.all",
            "Unmarked all force loaded chunks in %s",
            [dimension],
        ),
        Force::List if positions.is_empty() => team::argument_error(
            "commands.forceload.added.none",
            vec![string(id)],
            format!("No force loaded chunks were found in {id}"),
        ),
        Force::List => {
            // LongSet.longStream().sorted() uses signed packed longs.
            positions.sort_unstable_by_key(|pos| pos.packed());
            let size = positions.len();
            let text = label(
                positions
                    .into_iter()
                    .map(chunk)
                    .collect::<Vec<_>>()
                    .join(", "),
            );
            if size == 1 {
                translated(
                    "commands.forceload.list.single",
                    "A force loaded chunk was found in %s at: %s",
                    [dimension, text],
                )
            } else {
                translated(
                    "commands.forceload.list.multiple",
                    "%s force loaded chunks were found in %s at: %s",
                    [count(size), dimension, text],
                )
            }
        }
        Force::Change { min, max, add } => match positions.as_slice() {
            [] => failure(if add {
                "No chunks were marked for force loading"
            } else {
                "No chunks were removed from force loading"
            }),
            [pos] => {
                let (key, text) = if add {
                    (
                        "commands.forceload.added.single",
                        "Marked chunk %s in %s to be force loaded",
                    )
                } else {
                    (
                        "commands.forceload.removed.single",
                        "Unmarked chunk %s in %s for force loading",
                    )
                };
                translated(key, text, [label(chunk(*pos)), dimension])
            }
            many => {
                let (key, text) = if add {
                    (
                        "commands.forceload.added.multiple",
                        "Marked %s chunks in %s from %s to %s to be force loaded",
                    )
                } else {
                    (
                        "commands.forceload.removed.multiple",
                        "Unmarked %s chunks in %s from %s to %s for force loading",
                    )
                };
                translated(
                    key,
                    text,
                    [
                        count(many.len()),
                        dimension,
                        label(chunk(min)),
                        label(chunk(max)),
                    ],
                )
            }
        },
    }
}

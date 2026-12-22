//! Live Canvas administration is shared by players and the console.
pub(in crate::play) mod help;
use super::team::{Reply, failure};
use super::*;
use crate::commands::{CanvasChange, CanvasCommand, TickHandle, canvas::CATEGORIES};
use crate::play::limits::Limits;

pub(in crate::play) fn run(
    worlds: Option<&dimensions::Worlds>,
    current: &World,
    time: &time::Time,
    limits: &Arc<Limits>,
    source: Option<[f64; 3]>,
    request: CanvasCommand,
) -> Reply {
    let global = worlds.map_or(current, |worlds| worlds.primary().as_ref());
    let each_level = |apply: &dyn Fn(&World) -> io::Result<()>| -> io::Result<()> {
        if let Some(worlds) = worlds {
            for level in worlds.active_levels() {
                apply(&level.world)?;
            }
            Ok(())
        } else {
            apply(current)
        }
    };
    if let CanvasCommand::Rate(rate) = request {
        return match each_level(&|world| world.live.set_rate(rate).map_err(io::Error::other)) {
            Ok(()) => Reply::plain(String::new()),
            Err(e) => failure(e.to_string()),
        };
    }
    let region_chunk = |x: Option<i32>, z: Option<i32>| {
        let [px, _, pz] = source.ok_or_else(|| {
            failure("You must be a player to execute with local arguments")
        })?;
        Ok(crate::region::ChunkPos::new(
            x.unwrap_or(px.floor() as i32) >> 4,
            z.unwrap_or(pz.floor() as i32) >> 4,
        ))
    };
    if let CanvasCommand::Query(handle) = request {
        let (label, control) = match handle {
            TickHandle::Global | TickHandle::Server => ("Global".into(), global.live.global_control()),
            TickHandle::Region(x, z) => {
                let chunk = match region_chunk(x, z) {
                    Ok(chunk) => chunk,
                    Err(reply) => return reply,
                };
                (format!("Region at chunk {} {}", chunk.x, chunk.z), current.live.control(chunk))
            }
        };
        let Some(control) = control else {
            return failure(format!("No tick handle for {label}"));
        };
        let state = if control.is_frozen() { "paused" } else { "running" };
        let sprint = if control.is_sprinting() { ", sprinting" } else { "" };
        let rate = current.live.tick_rate().tps();
        return Reply::plain(format!("{label} | {rate} TPS | {state}{sprint}"));
    }
    if let CanvasCommand::Tick(action, handle) = request {
        use crate::tick::Action;
        let result = match handle {
            TickHandle::Global | TickHandle::Server => each_level(&|world| {
                world
                    .live
                    .post_console(action, handle == TickHandle::Server)
            }),
            TickHandle::Region(x, z) => {
                let chunk = match region_chunk(x, z) {
                    Ok(chunk) => chunk,
                    Err(reply) => return reply,
                };
                let Some(control) = current.live.control(chunk) else {
                    return failure("No region exists at the specified block coordinates");
                };
                control.post_console(action).map_err(io::Error::other)
            }
        };
        if let Err(e) = result {
            return failure(e.to_string());
        }
        let text = match action {
            Action::Pause => "pause running game elements".to_string(),
            Action::Play => "run game elements".to_string(),
            Action::Walk => "stop sprinting".to_string(),
            Action::Sprint(ticks) => format!("sprint for {ticks} ticks"),
            Action::Step(ticks) => format!("step for {ticks} ticks"),
            Action::StopStepping => "stop stepping".to_string(),
        };
        return Reply::plain(format!("Posted to marked schedule handles to {text}"));
    }
    if let CanvasCommand::Distance {
        simulation,
        level,
        change,
    } = &request
    {
        let world = worlds
            .and_then(|levels| {
                levels.levels.iter().find(|mount| {
                    mount.world.dimension().id().strip_prefix("minecraft:") == Some(level.as_str())
                })
            })
            .map(|mount| mount.world.as_ref())
            .or_else(|| {
                (current.dimension().id().strip_prefix("minecraft:") == Some(level.as_str()))
                    .then_some(current)
            });
        let Some(world) = world else {
            return failure(format!("Unknown dimension '{level}'"));
        };
        let update = match change {
            CanvasChange::Get => None,
            CanvasChange::Set(value) => Some(*value),
            CanvasChange::Reset => Some(-1),
        };
        let distance = match world.canvas_distance(*simulation, update) {
            Ok(distance) => distance,
            Err(e) => return failure(e.to_string()),
        };
        let name = if *simulation { "Simulation" } else { "View" };
        let mut result = Reply::plain(match change {
            CanvasChange::Get => format!("{name} distance of level \"{level}\" is {distance}"),
            CanvasChange::Set(_) => {
                println!(
                    "Set {} distance of level \"{level}\" to {distance}",
                    name.to_ascii_lowercase()
                );
                String::new()
            }
            CanvasChange::Reset => String::new(),
        });
        result.value = if *change == CanvasChange::Reset {
            1
        } else {
            distance
        };
        return result;
    }
    let limits = limits.clone();
    time.on_global(global, move |_| {
        match &request {
            CanvasCommand::Players { count, persist } => {
                // DedicatedServer.setMaxPlayers stores through settings.update
                // even when the optional second forceSave was omitted.
                limits.set_maximum(*count as usize, *persist)?;
                println!("Set max player count to {count}");
                Ok(Reply::plain(String::new()))
            }
            CanvasCommand::Cap { category, change } => {
                let Some(index) = CATEGORIES
                    .iter()
                    .position(|key| key.eq_ignore_ascii_case(category))
                else {
                    return Ok(failure(format!(
                        "Unknown category by name of \"{category}\""
                    )));
                };
                let category = category.to_ascii_uppercase();
                let text = match change {
                    CanvasChange::Get => format!(
                        "Category by name of \"{category}\" has a limit of {}",
                        limits.limit(index)
                    ),
                    CanvasChange::Reset => format!(
                        "Reset limit of \"{category}\" to default value, {}",
                        limits.change(index, None)
                    ),
                    CanvasChange::Set(value) => format!(
                        "Set limit of \"{category}\" to {}",
                        limits.change(index, Some(*value))
                    ),
                };
                Ok(Reply::plain(text))
            }
            CanvasCommand::Distance { .. }
            | CanvasCommand::Tick(..)
            | CanvasCommand::Rate(_)
            | CanvasCommand::Query(_) => {
                unreachable!()
            }
        }
    })
    .unwrap_or_else(|e| failure(e.to_string()))
}

const WARNINGS: [&str; 2] = [
    "Some configuration options cannot be changed at runtime or may work incorrectly after reloading.",
    "This command is unsupported. If you encounter issues, please run /stop",
];

fn apply_reload(worlds: &dimensions::Worlds, clock: &time::Time) -> io::Result<()> {
    let start = std::time::Instant::now();
    worlds.reload_canvas(clock)?;
    let elapsed = start.elapsed();
    let length = match elapsed.as_secs() {
        0 if elapsed.as_nanos() < 1_000 => format!("{}ns", elapsed.as_nanos()),
        0 => format!("{}ms", elapsed.as_millis()),
        s @ 1..60 => format!("{s}s"),
        s => {
            let (n, unit) = match s {
                60..3600 => (s / 60, "minute"),
                3600..86400 => (s / 3600, "hour"),
                _ => (s / 86400, "day"),
            };
            format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
        }
    };
    println!("Reloaded all Canvas solid and patch configurations in {length}");
    Ok(())
}

pub(in crate::play) fn reload_console(
    worlds: &dimensions::Worlds,
    clock: &time::Time,
) -> io::Result<String> {
    let warnings = WARNINGS.join("\n");
    apply_reload(worlds, clock).map_err(|e| io::Error::other(format!("{warnings}\n{e}")))?;
    Ok(warnings)
}

pub(super) fn reload(session: &mut Session<'_>) -> io::Result<()> {
    for warning in WARNINGS {
        session.system_message(time::global_failure(warning.to_owned()))?;
    }
    let result = session
        .worlds
        .ok_or_else(|| io::Error::other("No mounted worlds"))
        .and_then(|worlds| apply_reload(worlds, session.time));
    match result {
        Ok(()) => Ok(()),
        Err(e) => session.system_message(time::global_failure(e.to_string())),
    }
}

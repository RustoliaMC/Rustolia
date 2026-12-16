use super::LocalServer;
use crate::region::ChunkPos;
use crate::tick::{Action, TickRate};
use std::io;

const TICK_USAGE: &str = concat!(
    "tick query [target] | tick rate <tps> | tick pause|play|walk <target> | tick sprint <ticks> <target>\n",
    "target = global | server | <block-x> <block-z> | chunk <x> <z>"
);

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, message)
}

fn target_chunk(args: &[&str]) -> io::Result<ChunkPos> {
    let coordinate = |value: &str| {
        value
            .parse::<i32>()
            .map_err(|_| invalid("Console tick targets require absolute integer coordinates"))
    };
    match args {
        // RegionTickSubCommand takes block coordinates. A host has no
        // player-relative origin and can also name a chunk explicitly.
        [x, z] => Ok(ChunkPos::new(coordinate(x)? >> 4, coordinate(z)? >> 4)),
        [unit, x, z] if unit.eq_ignore_ascii_case("chunk") => {
            Ok(ChunkPos::new(coordinate(x)?, coordinate(z)?))
        }
        _ => Err(invalid(TICK_USAGE)),
    }
}

impl LocalServer {
    /// Report a failed or stopped tick executor while the server is running.
    pub fn check_health(&self) -> io::Result<()> {
        self.worlds.executors().try_for_each(|executor| {
            executor
                .as_ref()
                .map_or(Ok(()), |executor| executor.check_health())
        })
    }

    /// Dedicated console arguments following the tick command. Schedule
    /// handles drain their own action queues at the next tick boundary.
    pub fn tick_command(&self, args: &[&str]) -> io::Result<String> {
        let (action, target) = match args {
            ["query"] => return Ok(self.runtime_summary()),
            ["rate", value] => {
                let rate = value
                    .parse::<f32>()
                    .ok()
                    .filter(|_| value.bytes().all(|c| c.is_ascii_digit() || c == b'.'))
                    .and_then(|tps| TickRate::new(tps).ok())
                    .ok_or_else(|| invalid("Tick rate must be between 0.01 and 10000 TPS"))?;
                for level in self.worlds.active_levels() {
                    level.world.live.set_rate(rate).map_err(io::Error::other)?;
                }
                return Ok(format!("Tick rate set to {} TPS", rate.tps()));
            }
            ["query", target @ ..] => (None, target),
            ["pause", target @ ..] => (Some(Action::Pause), target),
            ["play" | "resume", target @ ..] => (Some(Action::Play), target),
            ["walk", target @ ..] => (Some(Action::Walk), target),
            ["sprint", value, target @ ..] => {
                let ticks = value
                    .parse::<i64>()
                    .ok()
                    .filter(|n| !value.starts_with('+') && (0..=100_000).contains(n))
                    .ok_or_else(|| invalid("Sprint duration must be 0 to 100000 ticks"))?;
                (Some(Action::Sprint(ticks)), target)
            }
            _ => return Err(invalid(TICK_USAGE)),
        };
        if let [scope] = target
            && (scope.eq_ignore_ascii_case("server") || scope.eq_ignore_ascii_case("global"))
        {
            let Some(action) = action else {
                return Ok(self.runtime_summary());
            };
            for executor in self.worlds.executors() {
                if let Some(executor) = executor.as_ref() {
                    executor.post_console(action, scope.eq_ignore_ascii_case("server"))?;
                }
            }
            return Ok(format!("Requested {} for {scope}", args[0]));
        }
        let chunk = target_chunk(target)?;
        let name = format!("region at chunk {} {}", chunk.x, chunk.z);
        let control = self
            .world
            .live
            .control(chunk)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, format!("No {name}")))?;
        if let Some(action) = action {
            control
                .post_console(action)
                .map_err(|_| io::Error::other("Region changed, retry command"))?;
            return Ok(format!("Requested {} for {name}", args[0]));
        }
        let state = if control.is_frozen() {
            "paused"
        } else {
            "running"
        };
        let sprint = if control.is_sprinting() {
            ", sprinting"
        } else {
            ""
        };
        Ok(format!("{name} | {state}{sprint}"))
    }

    pub fn runtime_summary(&self) -> String {
        let Some(runtime) = self.worlds.executors[0]
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|executor| executor.snapshot())
        else {
            return "Scheduler busy, retry status".into();
        };
        let state = if runtime.stopped { "Stopped | " } else { "" };
        let paused = if runtime.global_frozen {
            ", paused"
        } else {
            ""
        };
        let sprint = if runtime.global_sprinting {
            ", sprinting"
        } else {
            ""
        };
        let tps = runtime
            .global_tps
            .map_or_else(|| "warming up".into(), |rate| format!("{rate:.2}"));
        let chunks = self
            .world
            .loaded_view_chunks()
            .map_or_else(|| "busy".into(), |count| count.to_string());
        format!(
            "{state}Global TPS {tps} (target {}{paused}{sprint}) | {} global ticks | {} region ticks | \
             {} workers | {} regions | {chunks} loaded view chunks | {} pending tasks",
            runtime.target_tps,
            runtime.stats.global_ticks,
            runtime.stats.region_ticks,
            runtime.workers,
            runtime.regions,
            runtime.pending,
        )
    }
}

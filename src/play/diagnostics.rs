use super::LocalServer;
use std::io;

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
        Self::execute_console_tick(&self.worlds, args, &|| self.runtime_summary())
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

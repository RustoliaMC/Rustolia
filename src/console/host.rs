//! Dedicated console and autosaves run on the host thread, outside tick workers.

use rustolia::moonrise_paper::runtime::FoliaWatchdogThread;
use rustolia::play::LocalServer;
use rustolia::scheduler::TickWorld;
use std::io::{self, BufRead};
use std::num::NonZeroUsize;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

const HEALTH_CHECK_INTERVAL: Duration = Duration::from_secs(1);

enum Event {
    Command(io::Result<String>),
    Stop,
}

pub(super) fn scheduler_command(
    live: &TickWorld,
    command: &[&str],
    output: super::ConsoleOutput,
) -> bool {
    match command {
        ["workers", count] => match count.parse::<NonZeroUsize>() {
            Ok(count) => match live.resize_workers(count) {
                Ok(()) => output.line("Worker count: ", format_args!("{}", live.worker_count())),
                Err(error) => output.error("Worker resize failed: ", format_args!("{error}")),
            },
            Err(_) => output.error("", format_args!("Worker count must be a positive integer.")),
        },
        ["workers", ..] => output.error("", format_args!("Usage: workers <count>")),
        ["profiler" | "spark"] => {
            if let Some(snapshot) = live.spark_snapshot() {
                let global_tps = snapshot
                    .global_tps
                    .map_or_else(|| "unavailable".to_owned(), |tps| format!("{tps:.2}"));
                output.line(
                    "Region Profiler V2 / Spark ",
                    format_args!(
                        "policy={:?} workers={} regions={} global_tps={global_tps} target_tps={} pending={} global_frozen={} sprinting={}",
                        snapshot.policy,
                        snapshot.worker_count,
                        snapshot.world.regions.len(),
                        snapshot.target_tps,
                        snapshot.pending_tasks,
                        snapshot.global_frozen,
                        snapshot.global_sprinting,
                    ),
                );
            } else {
                output.error("", format_args!("Region profiler snapshot unavailable."));
            }
        }
        _ => return false,
    }
    true
}

pub(super) fn live_command(
    server: &LocalServer,
    command: &[&str],
    output: &mut super::ConsoleOutput,
) -> bool {
    match command {
        ["reload-config"] => match server.reload_config() {
            Ok(report) => output.config_reloaded(report),
            Err(error) => output.error("Configuration reload failed: ", format_args!("{error}")),
        },
        ["datapack", "list"] | ["datapack", "list", "enabled"] => {
            output.line("", format_args!("{}", server.datapack_list()));
        }
        ["datapack", "reload"] => match server.reload_datapacks() {
            Ok(summary) => output.line("Reloaded data packs. ", format_args!("{summary}")),
            Err(error) => output.error("Data pack reload failed: ", format_args!("{error}")),
        },
        ["workers" | "profiler" | "spark", ..] => {
            return scheduler_command(&server.world_access().scheduler(), command, *output);
        }
        _ => return false,
    }
    true
}

pub(super) fn run(
    server: &LocalServer,
    interval: Option<Duration>,
    options: &rustolia::config::Autosave,
    mut output: super::ConsoleOutput,
) -> io::Result<()> {
    // ctrlc invokes this closure on a dedicated thread. Its sender also
    // keeps the service alive when a supervisor supplies no stdin.
    let (input, events) = mpsc::sync_channel(1);
    let interrupt = input.clone();
    ctrlc::set_handler(move || {
        let _ = interrupt.send(Event::Stop);
    })
    .map_err(io::Error::other)?;

    // A terminal read can block indefinitely. The reader owns no server
    // state and must not be joined when a signal requests shutdown.
    thread::Builder::new()
        .name("rustolia-stdin".into())
        .spawn(move || {
            for line in io::stdin().lock().lines() {
                if input.send(Event::Command(line)).is_err() {
                    break;
                }
            }
        })?;
    server.check_health()?;
    println!("Ready on {}", server.address());

    let interval = interval.filter(|period| !period.is_zero());
    let mut last_save = Instant::now();
    let mut last_health_check = last_save;
    loop {
        // Wake even when stdin is closed and periodic saves are disabled.
        // Only an observed executor failure or stop ends the service.
        let health_wait = HEALTH_CHECK_INTERVAL.saturating_sub(last_health_check.elapsed());
        let wait = interval.map_or(health_wait, |period| {
            period.saturating_sub(last_save.elapsed()).min(health_wait)
        });
        let event = events.recv_timeout(wait);
        server.check_health()?;
        match event {
            Ok(Event::Stop) => return Ok(()),
            Ok(Event::Command(line)) => {
                let line = line?;
                if super::dispatch(
                    server,
                    &line,
                    true,
                    Some(options.autosave_pearls),
                    &mut output,
                )? {
                    return Ok(());
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => {
                return Err(io::Error::other("console and signal handlers disconnected"));
            }
        }

        let now = Instant::now();
        if now.duration_since(last_health_check) >= HEALTH_CHECK_INTERVAL {
            last_health_check = now;
            for alert in server.poll_watchdog(now) {
                let worker = &alert.tick.thread;
                output.error(
                    "",
                    format_args!(
                        "{}\n{}\nCurrent Thread: {}\n\tPID: {:?}",
                        alert.message(),
                        FoliaWatchdogThread::BREAK_LINE,
                        worker.name().unwrap_or("<unnamed>"),
                        worker.id(),
                    ),
                );
            }
        }

        // Check even under continuous input. Serialize with manual saves
        // and start a fresh interval after each attempt, including failures.
        if interval.is_some_and(|period| last_save.elapsed() >= period) {
            if let Err(error) = server.autosave(options) {
                output.error("Autosave failed: ", format_args!("{error}"));
            }
            last_save = Instant::now();
        }
    }
}

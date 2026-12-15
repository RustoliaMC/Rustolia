//! Dedicated player files and watchdog shutdown.

use super::{
    core::{Bootstrap, ServerInterface, unix_millis},
    players::{CivilTime, NameAndId, PlayerId, conversion::read_list, write_atomic},
    rcon::GenericThread,
};
use serde_json::Value;
use std::{
    collections::HashMap,
    fmt::Write,
    fs, io,
    path::{Path, PathBuf},
    sync::{Arc, atomic::Ordering},
    thread,
    time::{Duration, Instant, SystemTime},
};

pub struct DedicatedPlayerList {
    server: Arc<dyn ServerInterface>,
    directory: PathBuf,
    pub view_distance: i32,
    pub simulation_distance: i32,
    pub using_whitelist: bool,
    user_bans: Vec<Value>,
    ip_bans: Vec<Value>,
    operators: HashMap<PlayerId, Value>,
    whitelist: HashMap<PlayerId, Value>,
}

impl DedicatedPlayerList {
    pub fn new(
        server: Arc<dyn ServerInterface>,
        directory: PathBuf,
        view_distance: i32,
        simulation_distance: i32,
    ) -> Self {
        Self {
            server,
            directory,
            view_distance,
            simulation_distance,
            using_whitelist: false,
            user_bans: Vec::new(),
            ip_bans: Vec::new(),
            operators: HashMap::new(),
            whitelist: HashMap::new(),
        }
    }

    pub fn load_and_save_files(&mut self, mut warn: impl FnMut(&str, &io::Error)) {
        for (file, entries) in [
            ("banned-players.json", &mut self.user_bans),
            ("banned-ips.json", &mut self.ip_bans),
        ] {
            let path = self.directory.join(file);
            match read_list(&path) {
                Ok(rows) => {
                    let now = unix_millis(SystemTime::now()).div_euclid(1000) as i64;
                    *entries = rows
                        .into_iter()
                        .filter(|row| {
                            row.get("expires")
                                .and_then(Value::as_str)
                                .and_then(CivilTime::parse_seconds)
                                .is_none_or(|expiry| expiry > now)
                        })
                        .collect();
                }
                Err(error) => warn(file, &error),
            }
            if let Err(error) = save_list(&path, entries) {
                warn(file, &error);
            }
        }
        let ops_file = self.directory.join("ops.json");
        match read_profiles(&ops_file) {
            Ok(rows) => self.operators = rows,
            Err(error) => warn("ops.json", &error),
        }
        if let Err(error) = self.reload_whitelist() {
            warn("whitelist.json", &error);
        }
        if let Err(error) = save_profiles(&ops_file, &self.operators) {
            warn("ops.json", &error);
        }
        let whitelist = self.directory.join("whitelist.json");
        if !whitelist.exists()
            && let Err(error) = save_profiles(&whitelist, &self.whitelist)
        {
            warn("whitelist.json", &error);
        }
    }

    pub fn reload_whitelist(&mut self) -> io::Result<()> {
        self.whitelist = read_profiles(&self.directory.join("whitelist.json"))?;
        Ok(())
    }

    pub fn is_whitelisted(&self, player: &NameAndId) -> bool {
        !self.using_whitelist
            || self.operators.contains_key(&player.id)
            || self.whitelist.contains_key(&player.id)
    }
    pub fn can_bypass_player_limit(&self, player: &NameAndId) -> bool {
        self.operators
            .get(&player.id)
            .and_then(|entry| entry.get("bypassesPlayerLimit"))
            .and_then(Value::as_bool)
            .unwrap_or(false)
    }
    pub fn operator_ids(&self) -> impl Iterator<Item = &PlayerId> {
        self.operators.keys()
    }
    pub fn user_bans(&self) -> &[Value] {
        &self.user_bans
    }
    pub fn ip_bans(&self) -> &[Value] {
        &self.ip_bans
    }
    pub fn server(&self) -> &dyn ServerInterface {
        self.server.as_ref()
    }
}

fn read_profiles(path: &Path) -> io::Result<HashMap<PlayerId, Value>> {
    Ok(read_list(path)?
        .into_iter()
        .filter_map(|row| {
            let profile = NameAndId::from_json(row.as_object()?)?;
            Some((profile.id, row))
        })
        .collect())
}

fn save_list(path: &Path, rows: &[Value]) -> io::Result<()> {
    write_atomic(path, &serde_json::to_vec_pretty(rows)?)
}

fn save_profiles(path: &Path, profiles: &HashMap<PlayerId, Value>) -> io::Result<()> {
    let mut sorted: Vec<_> = profiles.iter().collect();
    sorted.sort_unstable_by_key(|(id, _)| **id);
    let rows: Vec<_> = sorted.into_iter().map(|(_, row)| row).collect();
    write_atomic(path, &serde_json::to_vec_pretty(&rows)?)
}

pub trait WatchdogHost: Send + Sync {
    fn is_running(&self) -> bool;
    fn next_tick_time(&self) -> Instant;
    fn milliseconds_per_tick(&self) -> f32;
    fn server_directory(&self) -> &Path;
    fn utc_offset_at(&self, _unix_seconds: i64) -> i32 {
        0
    }
    fn running_thread(&self) -> thread::ThreadId;
    fn system_report(&self) -> String;
    fn random_tick_speed(&self) -> String;
    fn level_stats(&self) -> Vec<(String, String)>;
    fn thread_info(&self) -> Vec<WatchdogThreadInfo>;
    fn log(&self, message: &str);
    fn shutdown(&self, status: i32, force_after: Duration);
}

pub struct WatchdogThreadInfo {
    pub id: thread::ThreadId,
    pub daemon: bool,
    /// Java thread state order: NEW, RUNNABLE, BLOCKED, WAITING, TIMED_WAITING, TERMINATED.
    pub state_order: u8,
    pub name: String,
    pub trace: String,
}

pub struct ServerWatchdog {
    worker: GenericThread,
}
impl ServerWatchdog {
    pub const MAX_SHUTDOWN_TIME: Duration = Duration::from_secs(10);
    pub const SHUTDOWN_STATUS: i32 = 1;

    pub fn start(host: Arc<dyn WatchdogHost>, max_tick_length: Duration) -> io::Result<Self> {
        let worker = GenericThread::start("Server Watchdog", move |running| {
            while running.load(Ordering::Acquire) && host.is_running() {
                let now = Instant::now();
                let next_tick = host.next_tick_time();
                if now.saturating_duration_since(next_tick) > max_tick_length {
                    Self::report_and_exit(host.as_ref(), now.duration_since(next_tick));
                    break;
                }
                let wait = next_tick
                    .checked_add(max_tick_length)
                    .map_or(Duration::from_secs(1), |deadline| {
                        deadline.saturating_duration_since(now)
                    });
                thread::park_timeout(wait.clamp(Duration::from_millis(1), Duration::from_secs(1)));
            }
        })?;
        Ok(Self { worker })
    }

    pub fn stop(&mut self) -> thread::Result<()> {
        self.worker.stop()
    }

    pub fn create_watchdog_crash_report(
        message: &str,
        main_thread: thread::ThreadId,
        mut threads: Vec<WatchdogThreadInfo>,
    ) -> String {
        threads.sort_by(|a, b| {
            (a.daemon, a.state_order, &a.name).cmp(&(b.daemon, b.state_order, &b.name))
        });
        let mut report = format!(
            "---- Minecraft Crash Report ----\n\nDescription: {message}\n\nWatchdog ({message})\n"
        );
        if let Some(main) = threads.iter().find(|thread| thread.id == main_thread) {
            let _ = writeln!(report, "{}", main.trace);
        }
        report.push_str("\n-- Thread Dump --\nThreads:");
        for thread in threads {
            let _ = write!(
                report,
                "\n{:?} {}\n{}",
                thread.id, thread.name, thread.trace
            );
        }
        report
    }

    fn report_and_exit(host: &dyn WatchdogHost, delay: Duration) {
        host.log(&format!(
            "A single server tick took {:.2} seconds (should be max {:.2})",
            delay.as_secs_f64(),
            host.milliseconds_per_tick() / 1000.0
        ));
        host.log("Considering it to be crashed, server will forcibly shutdown.");
        let mut report = Self::create_watchdog_crash_report(
            "Watching Server",
            host.running_thread(),
            host.thread_info(),
        );
        let _ = writeln!(
            report,
            "\n-- Performance stats --\nOverworld random tick rate: {}\nLevel stats:",
            host.random_tick_speed()
        );
        let levels = host
            .level_stats()
            .into_iter()
            .map(|(level, stats)| format!("{level}: {stats}"))
            .collect::<Vec<_>>()
            .join(",\n");
        let _ = writeln!(
            report,
            "{levels}\n\n-- System Details --\n{}",
            host.system_report()
        );
        let _ = Bootstrap::real_stdout_println(&format!("Crash report:\n{report}"));
        let seconds = unix_millis(SystemTime::now()).div_euclid(1000) as i64;
        let date = CivilTime::from_seconds(seconds, host.utc_offset_at(seconds)).filename_date();
        let parent = host.server_directory().join("crash-reports");
        let path = parent.join(format!("crash-{date}-server.txt"));
        match fs::create_dir_all(&parent).and_then(|_| write_atomic(&path, report.as_bytes())) {
            Ok(()) => host.log(&format!(
                "This crash report has been saved to: {}",
                path.display()
            )),
            Err(error) => host.log(&format!(
                "We were unable to save this crash report to disk: {error}"
            )),
        }
        host.shutdown(Self::SHUTDOWN_STATUS, Self::MAX_SHUTDOWN_TIME);
    }
}

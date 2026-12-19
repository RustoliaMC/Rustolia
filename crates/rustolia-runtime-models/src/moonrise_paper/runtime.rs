use super::region::{RegionKey, WorldId};
use super::{ChunkPos, lock};
use crate::region::RegionId;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct WatchdogRegion {
    pub id: RegionId,
    pub world: Arc<str>,
    pub center: Option<crate::region::ChunkPos>,
}

#[derive(Debug, Clone)]
pub struct RunningTick {
    pub started: Instant,
    pub region: Option<(RegionKey, ChunkPos)>,
    pub thread: thread::Thread,
    pub live_region: Option<WatchdogRegion>,
    last_print: Instant,
}
#[derive(Debug, Clone)]
pub struct WatchdogReport {
    pub tick: RunningTick,
    pub elapsed: Duration,
}
impl WatchdogReport {
    /// Render the Canvas log line for a live TickWorld report.
    pub fn message(&self) -> String {
        let ns = self.elapsed.as_nanos();
        let (unit, label) = match self.elapsed.as_secs() {
            ..60 => (1_000_000_000, "s"),
            60..3_600 => (60_000_000_000, " minute"),
            3_600..86_400 => (3_600_000_000_000, " hour"),
            _ => (86_400_000_000_000, " day"),
        };
        let decimal = (ns * 100 + unit / 2) / unit;
        let plural = if label != "s" && ns != unit { "s" } else { "" };
        let elapsed = format!("{}.{:02}{label}{plural}", decimal / 100, decimal % 100);
        if let Some(region) = &self.tick.live_region {
            let center = region
                .center
                .map_or_else(|| "null".into(), |p| format!("[{}, {}]", p.x, p.z));
            format!(
                "Tick region located in world '{}' around chunk '{center}' has not responded in {elapsed}:",
                region.world
            )
        } else {
            format!("Global region has not responded in {elapsed}:")
        }
    }
}
#[derive(Default)]
pub struct FoliaWatchdogThread {
    ticks: Mutex<Vec<(u64, RunningTick)>>,
}
impl FoliaWatchdogThread {
    pub const BREAK_LINE: &str = "----------------------------------------------------------";

    pub fn add_tick(
        &self,
        id: u64,
        started: Instant,
        region: Option<(RegionKey, ChunkPos)>,
        thread: thread::Thread,
    ) -> bool {
        self.insert(
            id,
            RunningTick {
                started,
                thread,
                region,
                live_region: None,
                last_print: started,
            },
        )
    }

    pub fn add_live_tick(&self, id: u64, region: Option<WatchdogRegion>) -> bool {
        let started = Instant::now();
        self.insert(
            id,
            RunningTick {
                started,
                thread: thread::current(),
                region: None,
                live_region: region,
                last_print: started,
            },
        )
    }

    fn insert(&self, id: u64, tick: RunningTick) -> bool {
        let mut ticks = lock(&self.ticks);
        if ticks.iter().any(|(key, _)| *key == id) {
            return false;
        }
        ticks.push((id, tick));
        true
    }
    pub fn remove_tick(&self, id: u64) -> bool {
        let mut ticks = lock(&self.ticks);
        let Some(index) = ticks.iter().position(|(key, _)| *key == id) else {
            return false;
        };
        ticks.remove(index);
        true
    }
    pub fn poll(&self, now: Instant, started: bool, shutting_down: bool) -> Vec<WatchdogReport> {
        if !started || shutting_down {
            return Vec::new();
        }
        self.poll_active(now, None)
    }

    /// Time in-flight ticks from readiness when they began during startup.
    pub fn poll_since(
        &self,
        now: Instant,
        ready_at: Option<Instant>,
        shutting_down: bool,
    ) -> Vec<WatchdogReport> {
        match ready_at {
            Some(ready_at) if !shutting_down => self.poll_active(now, Some(ready_at)),
            _ => Vec::new(),
        }
    }

    fn poll_active(&self, now: Instant, ready_at: Option<Instant>) -> Vec<WatchdogReport> {
        let mut reports = Vec::new();
        for (_, tick) in lock(&self.ticks).iter_mut() {
            let last_print = ready_at.map_or(tick.last_print, |ready| tick.last_print.max(ready));
            if now.saturating_duration_since(last_print) > Duration::from_secs(5) {
                let started = ready_at.map_or(tick.started, |ready| tick.started.max(ready));
                tick.last_print = now;
                reports.push(WatchdogReport {
                    tick: tick.clone(),
                    elapsed: now.saturating_duration_since(started),
                });
            }
        }
        reports
    }
    pub fn spawn(
        self: Arc<Self>,
        started: Arc<AtomicBool>,
        shutdown: Arc<AtomicBool>,
        mut report: impl FnMut(WatchdogReport) + Send + 'static,
    ) -> std::io::Result<JoinHandle<()>> {
        thread::Builder::new()
            .name("Folia Watchdog Thread".into())
            .spawn(move || {
                loop {
                    thread::park_timeout(Duration::from_secs(1));
                    if shutdown.load(Ordering::Acquire) {
                        return;
                    }
                    for stalled in self.poll(Instant::now(), started.load(Ordering::Acquire), false)
                    {
                        report(stalled);
                    }
                }
            })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShutdownStep {
    HaltScheduler(Duration),
    DumpAliveThreads,
    StopServer,
    DisconnectPlayers,
    RequestChunkHalt(WorldId),
    HaltChunkSystem(WorldId),
    FinishTeleports(RegionKey),
    CloseInventories(RegionKey),
    SaveRegion { region: RegionKey, last: bool },
    CloseEmptyWorld(WorldId),
    SaveLevel(WorldId),
    SaveGlobalData,
    SavePlayers,
    StopPartTwo,
}
pub trait ShutdownHost {
    type Error;
    fn worlds(&mut self) -> Vec<WorldId>;
    fn regions(&mut self, world: WorldId) -> Vec<RegionKey>;
    fn run(&mut self, step: ShutdownStep) -> Result<(), Self::Error>;
}
#[derive(Default)]
pub struct RegionShutdownThread {
    shutting_down: AtomicBool,
}
impl RegionShutdownThread {
    pub fn is_shutting_down(&self) -> bool {
        self.shutting_down.load(Ordering::Acquire)
    }
    pub fn run<H: ShutdownHost>(&self, host: &mut H) -> Vec<(ShutdownStep, H::Error)> {
        use ShutdownStep::*;
        if self.shutting_down.swap(true, Ordering::AcqRel) {
            return Vec::new();
        }
        let mut failures = Vec::new();
        let mut run = |host: &mut H, step| {
            if let Err(error) = host.run(step) {
                failures.push((step, error));
                false
            } else {
                true
            }
        };
        if !run(host, HaltScheduler(Duration::from_secs(60))) {
            run(host, DumpAliveThreads);
        }
        run(host, StopServer);
        run(host, DisconnectPlayers);
        let worlds = host.worlds();
        for &world in &worlds {
            run(host, RequestChunkHalt(world));
        }
        for &world in &worlds {
            run(host, HaltChunkSystem(world));
        }
        for &world in &worlds {
            for region in host.regions(world) {
                run(host, FinishTeleports(region));
            }
        }
        for world in worlds {
            let regions = host.regions(world);
            for &region in &regions {
                run(host, CloseInventories(region));
            }
            for (index, &region) in regions.iter().enumerate() {
                run(
                    host,
                    SaveRegion {
                        region,
                        last: index + 1 == regions.len(),
                    },
                );
            }
            if regions.is_empty() {
                run(host, CloseEmptyWorld(world));
            }
            run(host, SaveLevel(world));
        }
        run(host, SaveGlobalData);
        run(host, SavePlayers);
        run(host, StopPartTwo);
        failures
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TeleportLocation {
    pub world: WorldId,
    pub xyz: [f64; 3],
}
#[derive(Debug, Clone)]
pub struct TeleportOptions<C> {
    pub root_vehicle: bool,
    pub yaw: Option<f32>,
    pub pitch: Option<f32>,
    pub flags: u64,
    pub cause: C,
}
type Callback<T> = Box<dyn FnOnce(Option<T>) + Send>;
type Completion<T> = Arc<Mutex<Option<Callback<T>>>>;
pub trait TeleportHost: Send + Sync + 'static {
    type Entity: Copy + Send + 'static;
    type Cause: Send + 'static;
    /// Calls the callback with the live entity, or with None if its scheduler retires.
    fn schedule(
        &self,
        entity: Self::Entity,
        delay_ticks: u64,
        callback: Callback<Self::Entity>,
    ) -> bool;
    fn location(&self, entity: Self::Entity) -> Option<TeleportLocation>;
    fn root_vehicle(&self, entity: Self::Entity) -> Self::Entity;
    fn teleport_async(
        &self,
        entity: Self::Entity,
        to: TeleportLocation,
        options: TeleportOptions<Self::Cause>,
        done: Callback<Self::Entity>,
    );
}
pub struct TeleportUtils;
fn finish<T>(done: &Completion<T>, result: Option<T>) {
    let callback = lock(done).take();
    if let Some(callback) = callback {
        callback(result);
    }
}
impl TeleportUtils {
    pub fn teleport<H: TeleportHost>(
        host: Arc<H>,
        from: H::Entity,
        to: H::Entity,
        options: TeleportOptions<H::Cause>,
        pre_teleport: impl FnOnce(H::Entity) -> bool + Send + 'static,
        done: Callback<H::Entity>,
    ) {
        let done = Arc::new(Mutex::new(Some(done)));
        let target_done = Arc::clone(&done);
        let target_host = Arc::clone(&host);
        if !host.schedule(
            to,
            1,
            Box::new(move |target| {
                let Some(location) = target.and_then(|target| target_host.location(target)) else {
                    finish(&target_done, None);
                    return;
                };
                let source_host = Arc::clone(&target_host);
                let source_done = Arc::clone(&target_done);
                if !target_host.schedule(
                    from,
                    1,
                    Box::new(move |source| {
                        let Some(source) = source.filter(|entity| pre_teleport(*entity)) else {
                            finish(&source_done, None);
                            return;
                        };
                        let vehicle = if options.root_vehicle {
                            source_host.root_vehicle(source)
                        } else {
                            source
                        };
                        source_host.teleport_async(
                            vehicle,
                            location,
                            options,
                            Box::new(move |entity| finish(&source_done, entity)),
                        );
                    }),
                ) {
                    finish(&target_done, None);
                }
            }),
        ) {
            finish(&done, None);
        }
    }
}

pub struct CommandUtil;
impl CommandUtil {
    pub fn sorted_list<T>(
        values: impl IntoIterator<Item = T>,
        prefix: &str,
        transform: impl FnMut(T) -> Option<String>,
    ) -> Vec<String> {
        let prefix = prefix.to_lowercase();
        let mut matches: Vec<_> = values
            .into_iter()
            .filter_map(transform)
            .map(|item| (item.to_lowercase(), item))
            .filter(|(folded, _)| folded.starts_with(&prefix))
            .collect();
        matches.sort_by(|a, b| a.0.cmp(&b.0));
        matches.into_iter().map(|(_, item)| item).collect()
    }
    pub fn tps_hue(tps: f64, rate: f64) -> f64 {
        if !rate.is_finite() || rate <= 0.0 || !tps.is_finite() {
            return 0.0;
        }
        Self::hue(
            ((rate - tps) / rate).abs().min(1.0),
            &[
                (0.0, 140.0),
                (0.1, 70.0),
                (0.25, 30.0),
                (0.5, 10.0),
                (1.0, 0.0),
            ],
        )
    }
    pub fn mspt_hue(mspt: f64, rate: f64) -> f64 {
        if !rate.is_finite() || rate <= 0.0 || !mspt.is_finite() {
            return 0.0;
        }
        Self::utilisation_hue(mspt.abs() * rate / 1000.0)
    }
    pub fn utilisation_hue(utilisation: f64) -> f64 {
        Self::hue(
            utilisation.abs().min(1.0),
            &[
                (0.0, 140.0),
                (0.3, 130.0),
                (0.5, 90.0),
                (0.7, 30.0),
                (0.8, 15.0),
                (1.0, 0.0),
            ],
        )
    }
    fn hue(value: f64, stops: &[(f64, f64)]) -> f64 {
        for window in stops.windows(2) {
            if let [(start, a), (end, b)] = window
                && value <= *end
            {
                return a + (b - a) * (value - start) / (end - start);
            }
        }
        0.0
    }
    pub fn find_player<'a, T>(
        name: &str,
        players: impl IntoIterator<Item = (&'a str, T)>,
    ) -> Option<T> {
        let name = name.to_lowercase();
        players
            .into_iter()
            .find(|(candidate, _)| candidate.to_lowercase() == name)
            .map(|(_, player)| player)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TickReport {
    pub tps: f64,
    pub mspt: f64,
    pub utilisation: f64,
}
#[derive(Debug, Clone)]
pub struct RegionHealth {
    pub region: RegionKey,
    pub center: Option<ChunkPos>,
    pub report_15s: Option<TickReport>,
    pub report_1m: Option<TickReport>,
    pub chunks: usize,
    pub players: usize,
    pub entities: usize,
    pub sprinting: bool,
}
#[derive(Debug)]
pub struct ServerHealth<'a> {
    pub min_tps: f64,
    pub median_tps: f64,
    pub max_tps: f64,
    pub total_utilisation: f64,
    pub thread_count: usize,
    pub total_regions: usize,
    pub chunk_generation_rate: f64,
    pub chunk_load_rate: f64,
    pub busiest_regions: Vec<&'a RegionHealth>,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HealthMode {
    Server,
    Region,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HealthError {
    ConsoleRegion,
    InvalidMode(String),
    InvalidCount(String),
}
pub struct CommandServerHealth;
impl CommandServerHealth {
    pub const PERMISSION: &str = "bukkit.command.tps";
    pub fn mode(sender_is_entity: bool, arg: Option<&str>) -> Result<HealthMode, HealthError> {
        match arg.unwrap_or("server").to_ascii_lowercase().as_str() {
            "server" => Ok(HealthMode::Server),
            "region" if sender_is_entity => Ok(HealthMode::Region),
            "region" => Err(HealthError::ConsoleRegion),
            _ => Err(HealthError::InvalidMode(arg.unwrap_or_default().into())),
        }
    }
    pub fn region_count(arg: Option<&str>) -> Result<usize, HealthError> {
        let count = arg
            .map(str::parse::<i32>)
            .transpose()
            .map_err(|_| HealthError::InvalidCount(arg.unwrap_or_default().into()))?
            .unwrap_or(3);
        Ok(count.max(0) as usize)
    }
    pub fn tab_complete(sender_is_entity: bool, prefix: &str) -> Vec<String> {
        let options = if sender_is_entity {
            &["server", "region"][..]
        } else {
            &["server"][..]
        };
        CommandUtil::sorted_list(options, prefix, |value| Some((*value).into()))
    }
    pub fn server_report(
        regions: &[RegionHealth],
        global: TickReport,
        target_rate: f64,
        thread_count: usize,
        count: usize,
        rates: (f64, f64),
    ) -> ServerHealth<'_> {
        let mut tps: Vec<_> = regions
            .iter()
            .map(|region| region.report_15s.map_or(target_rate, |report| report.tps))
            .collect();
        tps.sort_by(f64::total_cmp);
        let (min, median, max) = if tps.is_empty() {
            (target_rate, target_rate, target_rate)
        } else {
            let middle = tps.len() / 2;
            let median = if tps.len() % 2 == 0 {
                (tps[middle - 1] + tps[middle]) / 2.0
            } else {
                tps[middle]
            };
            (tps[0], median, tps[tps.len() - 1])
        };
        let mut busiest: Vec<_> = regions.iter().collect();
        busiest.sort_by(|a, b| {
            let util =
                |region: &RegionHealth| region.report_15s.map_or(0.0, |report| report.utilisation);
            util(b).total_cmp(&util(a))
        });
        busiest.truncate(count);
        busiest.retain(|region| region.center.is_some() && region.report_15s.is_some());
        ServerHealth {
            min_tps: min,
            median_tps: median,
            max_tps: max,
            thread_count,
            total_regions: regions.len(),
            total_utilisation: global.utilisation
                + regions
                    .iter()
                    .filter_map(|region| region.report_15s)
                    .map(|report| report.utilisation)
                    .sum::<f64>(),
            chunk_generation_rate: rates.0,
            chunk_load_rate: rates.1,
            busiest_regions: busiest,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn watchdog_ignores_startup_and_times_warnings_from_readiness() {
        let start = Instant::now();
        let ready = start + Duration::from_secs(60);
        let watchdog = FoliaWatchdogThread::default();
        assert!(watchdog.add_tick(1, start, None, thread::current()));
        assert!(watchdog.poll(ready, false, false).is_empty());
        assert!(watchdog.poll_since(ready, None, false).is_empty());
        assert!(watchdog.poll_since(ready, Some(ready), false).is_empty());
        let reports =
            watchdog.poll_since(ready + Duration::from_millis(17_980), Some(ready), false);
        assert_eq!(reports.len(), 1);
        assert_eq!(
            reports[0].message(),
            "Global region has not responded in 17.98s:"
        );
    }

    #[test]
    fn watchdog_threshold_and_repeat_interval_are_strict() {
        let start = Instant::now();
        let watchdog = FoliaWatchdogThread::default();
        assert!(watchdog.add_tick(1, start, None, thread::current()));
        assert!(
            watchdog
                .poll(start + Duration::from_secs(5), true, false)
                .is_empty()
        );
        assert_eq!(
            watchdog
                .poll(start + Duration::from_secs(6), true, false)
                .len(),
            1
        );
        assert!(
            watchdog
                .poll(start + Duration::from_secs(11), true, false)
                .is_empty()
        );
        assert_eq!(
            watchdog.poll(start + Duration::from_secs(12), true, false)[0].elapsed,
            Duration::from_secs(12)
        );
        assert!(watchdog.remove_tick(1));
    }

    #[test]
    fn shutdown_flushes_world_without_regions_and_continues_after_timeout() {
        #[derive(Default)]
        struct Host(Vec<ShutdownStep>);
        impl ShutdownHost for Host {
            type Error = ();
            fn worlds(&mut self) -> Vec<WorldId> {
                vec![1, 2]
            }
            fn regions(&mut self, world: WorldId) -> Vec<RegionKey> {
                if world == 1 {
                    vec![RegionKey { world, region: 7 }]
                } else {
                    Vec::new()
                }
            }
            fn run(&mut self, step: ShutdownStep) -> Result<(), ()> {
                self.0.push(step);
                if matches!(step, ShutdownStep::HaltScheduler(_)) {
                    Err(())
                } else {
                    Ok(())
                }
            }
        }
        let mut host = Host::default();
        let shutdown = RegionShutdownThread::default();
        assert_eq!(shutdown.run(&mut host).len(), 1);
        assert_eq!(host.0[1], ShutdownStep::DumpAliveThreads);
        assert!(host.0.contains(&ShutdownStep::CloseEmptyWorld(2)));
        assert_eq!(host.0.last(), Some(&ShutdownStep::StopPartTwo));
    }
}

#[cfg(test)]
mod teleport_tests {
    use super::*;
    use std::collections::VecDeque;

    type Job = (u64, Callback<u64>);
    #[derive(Default)]
    struct Host {
        scheduled: Mutex<VecDeque<Job>>,
        teleports: Mutex<Vec<(u64, TeleportLocation, u64)>>,
    }
    impl TeleportHost for Host {
        type Entity = u64;
        type Cause = ();
        fn schedule(&self, entity: u64, delay_ticks: u64, callback: Callback<u64>) -> bool {
            assert_eq!(delay_ticks, 1);
            lock(&self.scheduled).push_back((entity, callback));
            true
        }
        fn location(&self, _entity: u64) -> Option<TeleportLocation> {
            Some(TeleportLocation {
                world: 5,
                xyz: [3., 4., 5.],
            })
        }
        fn root_vehicle(&self, entity: u64) -> u64 {
            entity + 100
        }
        fn teleport_async(
            &self,
            entity: u64,
            to: TeleportLocation,
            options: TeleportOptions<()>,
            done: Callback<u64>,
        ) {
            lock(&self.teleports).push((entity, to, options.flags));
            done(Some(entity));
        }
    }
    impl Host {
        fn tick(&self, entity: u64, retired: bool) {
            let (scheduled, job) = lock(&self.scheduled).pop_front().unwrap();
            assert_eq!(scheduled, entity);
            job((!retired).then_some(entity));
        }
    }
    fn options() -> TeleportOptions<()> {
        TeleportOptions {
            root_vehicle: true,
            yaw: None,
            pitch: None,
            flags: 9,
            cause: (),
        }
    }
    #[test]
    fn teleport_resolves_destination_then_source_and_handles_retirement() {
        let host = Arc::new(Host::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let retired_tx = tx.clone();
        TeleportUtils::teleport(
            Arc::clone(&host),
            1,
            2,
            options(),
            |_| true,
            Box::new(move |entity| tx.send(entity).unwrap()),
        );
        host.tick(2, false);
        assert!(lock(&host.teleports).is_empty());
        host.tick(1, false);
        assert_eq!(rx.try_recv().unwrap(), Some(101));
        assert_eq!(lock(&host.teleports)[0].2, 9);
        TeleportUtils::teleport(
            Arc::clone(&host),
            1,
            2,
            options(),
            |_| true,
            Box::new(move |entity| retired_tx.send(entity).unwrap()),
        );
        host.tick(2, false);
        host.tick(1, true);
        assert_eq!(rx.try_recv().unwrap(), None);
        assert_eq!(lock(&host.teleports).len(), 1);
    }

    #[test]
    fn health_statistics_use_configured_tick_rate_and_global_utilisation() {
        let region = RegionKey {
            world: 1,
            region: 1,
        };
        let report = TickReport {
            tps: 30.,
            mspt: 8.,
            utilisation: 0.32,
        };
        let regions = [
            RegionHealth {
                region,
                center: Some(ChunkPos::default()),
                report_15s: Some(report),
                report_1m: None,
                chunks: 12,
                players: 3,
                entities: 72,
                sprinting: false,
            },
            RegionHealth {
                region: RegionKey {
                    region: 2,
                    ..region
                },
                center: None,
                report_15s: None,
                report_1m: None,
                chunks: 0,
                players: 0,
                entities: 0,
                sprinting: false,
            },
        ];
        let health = CommandServerHealth::server_report(&regions, report, 40., 4, 3, (20., 12.));
        assert_eq!(
            (health.min_tps, health.median_tps, health.max_tps),
            (30., 35., 40.)
        );
        assert_eq!(health.total_utilisation, 0.64);
        assert_eq!(health.busiest_regions[0].region, region);
        assert_eq!(CommandUtil::tps_hue(36., 40.), 70.);
        assert_eq!(CommandUtil::mspt_hue(12.5, 40.), 90.);
    }
}

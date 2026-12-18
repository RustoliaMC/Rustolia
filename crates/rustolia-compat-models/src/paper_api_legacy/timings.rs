//! Legacy Aikar timings and the separate Spark profiling command.

use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::Arc,
};

#[path = "timing_history.rs"]
mod history;
pub use history::*;

pub const DEPRECATION_MESSAGE: &str = "[!] The timings profiler is in no-op mode and will be fully removed in a later update.\n    We recommend migrating to the spark profiler.\n    For more information please visit: https://github.com/PaperMC/Paper/discussions/10565";
pub const DEPRECATION_URL: &str = "https://github.com/PaperMC/Paper/discussions/10565";
pub const DEPRECATION_COLOR: u32 = 0xffc93a;
pub const MIN_HISTORY_INTERVAL: i32 = 1_200;
pub const MAX_HISTORY_FRAMES: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimingIdentifier {
    pub group: String,
    pub name: String,
}

impl TimingIdentifier {
    pub fn new(group: Option<&str>, name: impl Into<String>) -> Self {
        Self {
            group: group.unwrap_or("Minecraft").to_owned(),
            name: name.into(),
        }
    }
    pub fn verbose(&self) -> bool {
        self.name.starts_with("##")
    }
}

pub trait Timing {
    fn start_timing(&self) -> &Self {
        self
    }
    fn stop_timing(&self) {}
    fn start_timing_if_sync(&self) -> &Self {
        self.start_timing()
    }
    fn stop_timing_if_sync(&self) {
        self.stop_timing();
    }
    fn abort(&self) {}
    fn close(&self) {
        self.stop_timing_if_sync();
    }
    fn timing_handler(&self) -> Option<&TimingHandler>;
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NullTimingHandler;

impl Timing for NullTimingHandler {
    fn timing_handler(&self) -> Option<&TimingHandler> {
        None
    }
}

#[derive(Clone, Debug)]
pub struct TimingHandler {
    id: u64,
    identifier: TimingIdentifier,
    group_handler: Option<u64>,
    special: bool,
}

impl Timing for TimingHandler {
    fn timing_handler(&self) -> Option<&Self> {
        Some(self)
    }
}

impl TimingHandler {
    pub fn id(&self) -> u64 {
        self.id
    }
    pub fn identifier(&self) -> &TimingIdentifier {
        &self.identifier
    }
    pub fn is_enabled(&self) -> bool {
        false
    }
    pub fn is_special(&self) -> bool {
        self.special
    }
}

#[derive(Clone, Debug)]
pub struct UnsafeTimingHandler(pub Arc<TimingHandler>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AsyncTimingError;

impl UnsafeTimingHandler {
    pub fn start_timing(&self, primary_thread: bool) -> Result<&TimingHandler, AsyncTimingError> {
        primary_thread
            .then(|| self.0.start_timing())
            .ok_or(AsyncTimingError)
    }
    pub fn stop_timing(&self, primary_thread: bool) -> Result<(), AsyncTimingError> {
        if !primary_thread {
            return Err(AsyncTimingError);
        }
        self.0.stop_timing();
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub struct FullServerTickHandler(pub Arc<TimingHandler>);

impl FullServerTickHandler {
    pub fn start_timing<'a>(&'a self, timings: &mut Timings) -> &'a TimingHandler {
        timings.manager.apply_pending_settings();
        self.0.start_timing()
    }
    pub fn stop_timing(&self) {
        self.0.stop_timing();
    }
    pub fn is_violated(data: &TimingData) -> bool {
        data.current_tick_total() > 50_000_000
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimingsAudienceKind {
    Player,
    Console,
    RemoteConsole,
    Other,
}

pub trait TimingsAudience {
    fn kind(&self) -> TimingsAudienceKind {
        TimingsAudienceKind::Other
    }
    fn send_message(&mut self, message: &str);
    fn report_done(&mut self) {}
}

pub struct TimingsReportListener {
    audiences: Vec<Box<dyn TimingsAudience>>,
    on_done: Option<Box<dyn FnMut()>>,
    url: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmptyAudience;

impl TimingsReportListener {
    pub fn new(
        audiences: Vec<Box<dyn TimingsAudience>>,
        on_done: Option<Box<dyn FnMut()>>,
    ) -> Result<Self, EmptyAudience> {
        if audiences.is_empty() {
            return Err(EmptyAudience);
        }
        Ok(Self {
            audiences,
            on_done,
            url: None,
        })
    }
    pub fn audiences(&self) -> impl ExactSizeIterator<Item = &dyn TimingsAudience> {
        self.audiences.iter().map(Box::as_ref)
    }
    pub fn timings_url(&self) -> Option<&str> {
        self.url.as_deref()
    }
    pub fn done(&mut self, url: Option<String>) {
        self.url = url;
        if let Some(callback) = &mut self.on_done {
            callback();
        }
        for audience in &mut self.audiences {
            audience.report_done();
        }
    }
    pub fn add_console_if_needed(&mut self, console: impl FnOnce() -> Box<dyn TimingsAudience>) {
        if !self.audiences().any(|audience| {
            matches!(
                audience.kind(),
                TimingsAudienceKind::Console | TimingsAudienceKind::RemoteConsole
            )
        }) {
            self.audiences.push(console());
        }
    }
}

impl TimingsAudience for TimingsReportListener {
    fn send_message(&mut self, message: &str) {
        for audience in &mut self.audiences {
            audience.send_message(message);
        }
    }
    fn report_done(&mut self) {
        self.done(None);
    }
}

pub struct TimingsManager {
    handlers: HashMap<TimingIdentifier, Arc<TimingHandler>>,
    full_server_tick: FullServerTickHandler,
    timings_tick: Arc<TimingHandler>,
    plugin_group: Arc<TimingHandler>,
    pub url: String,
    pub hidden_configs: Vec<String>,
    pub privacy: bool,
    history: VecDeque<TimingHistory>,
    history_capacity: usize,
    needs_reset: bool,
    needs_recheck_enabled: bool,
}

impl Default for TimingsManager {
    fn default() -> Self {
        let full = Arc::new(TimingHandler {
            id: 1,
            identifier: TimingIdentifier::new(None, "Full Server Tick"),
            group_handler: None,
            special: true,
        });
        let tick = Arc::new(TimingHandler {
            id: 2,
            identifier: TimingIdentifier::new(None, "Timings Tick"),
            group_handler: Some(full.id),
            special: true,
        });
        let plugins = Arc::new(TimingHandler {
            id: 3,
            identifier: TimingIdentifier::new(None, "Plugins"),
            group_handler: None,
            special: false,
        });
        let handlers = [&full, &tick, &plugins]
            .into_iter()
            .map(|handler| (handler.identifier.clone(), Arc::clone(handler)))
            .collect();
        Self {
            handlers,
            full_server_tick: FullServerTickHandler(full),
            timings_tick: tick,
            plugin_group: plugins,
            url: "https://timings.aikar.co/".to_owned(),
            hidden_configs: Vec::new(),
            privacy: false,
            history: VecDeque::new(),
            history_capacity: MAX_HISTORY_FRAMES,
            needs_reset: false,
            needs_recheck_enabled: false,
        }
    }
}

impl TimingsManager {
    pub fn full_server_tick(&self) -> FullServerTickHandler {
        self.full_server_tick.clone()
    }
    pub fn timings_tick(&self) -> Arc<TimingHandler> {
        Arc::clone(&self.timings_tick)
    }
    pub fn plugin_group(&self) -> Arc<TimingHandler> {
        Arc::clone(&self.plugin_group)
    }
    pub fn handler(
        &mut self,
        identifier: TimingIdentifier,
        group: Option<&TimingHandler>,
    ) -> Arc<TimingHandler> {
        let id = self.handlers.len() as u64 + 1;
        let group_handler = group.and_then(|group| {
            self.handlers
                .get(group.identifier())
                .filter(|registered| std::ptr::eq(registered.as_ref(), group))
                .map(|registered| registered.id)
        });
        Arc::clone(self.handlers.entry(identifier.clone()).or_insert_with(|| {
            Arc::new(TimingHandler {
                id,
                identifier,
                group_handler,
                special: false,
            })
        }))
    }
    pub fn command_timing(
        &mut self,
        prefix: Option<&str>,
        command: &str,
        plugin: Option<&str>,
    ) -> Arc<TimingHandler> {
        let name = format!("Command: {}:{command}", prefix.unwrap_or("null"));
        if let Some(plugin) = plugin {
            self.plugin_timing(plugin, name)
        } else {
            self.handler(TimingIdentifier::new(None, name), None)
        }
    }
    fn plugin_timing(&mut self, plugin: &str, name: impl Into<String>) -> Arc<TimingHandler> {
        let plugins = self.plugin_group();
        let group = self.handler(
            TimingIdentifier::new(Some(plugin), "Combined Total"),
            Some(&plugins),
        );
        self.handler(TimingIdentifier::new(Some(plugin), name), Some(&group))
    }
    pub fn history(&self) -> &VecDeque<TimingHistory> {
        &self.history
    }
    pub fn push_history(&mut self, history: TimingHistory) {
        if self.history.len() == self.history_capacity {
            self.history.pop_front();
        }
        self.history.push_back(history);
    }
    fn resize_history(&mut self, capacity: usize) {
        self.history_capacity = capacity.max(1);
        while self.history.len() > self.history_capacity {
            self.history.pop_front();
        }
    }
    fn apply_pending_settings(&mut self) {
        if self.needs_reset {
            self.history.clear();
        }
        self.needs_reset = false;
        self.needs_recheck_enabled = false;
    }
}

#[derive(Default)]
pub struct Timings {
    pub manager: TimingsManager,
    verbose: bool,
    history_interval: Option<i32>,
    history_length: Option<i32>,
    bypass_maximum: bool,
    reports: Vec<Box<dyn TimingsAudience>>,
}

impl Timings {
    pub const NULL_HANDLER: NullTimingHandler = NullTimingHandler;
    pub fn is_enabled(&self) -> bool {
        false
    }

    /// Canvas's region threading patch forces this setting off.
    pub fn set_enabled(&mut self, _enabled: bool) {}
    pub fn is_verbose_enabled(&self) -> bool {
        self.verbose
    }
    pub fn set_verbose_enabled(&mut self, enabled: bool) {
        self.verbose = enabled;
        self.manager.needs_recheck_enabled = true;
    }
    pub fn of(&mut self, plugin: &str, name: &str, warn: impl FnOnce(&str)) -> Arc<TimingHandler> {
        warn(&format!(
            "Plugin '{plugin}' is creating timing '{name}' - this is deprecated behavior"
        ));
        self.manager.plugin_timing(plugin, name)
    }
    pub fn of_with_group(
        &mut self,
        plugin: &str,
        name: &str,
        group: Option<&TimingHandler>,
    ) -> Arc<TimingHandler> {
        self.manager
            .handler(TimingIdentifier::new(Some(plugin), name), group)
    }
    pub fn of_start(
        &mut self,
        plugin: &str,
        name: &str,
        group: Option<&TimingHandler>,
    ) -> Arc<TimingHandler> {
        let handler = self.of_with_group(plugin, name, group);
        handler.start_timing();
        handler
    }
    pub fn history_interval(&self) -> i32 {
        self.history_interval.unwrap_or(-1)
    }
    pub fn history_length(&self) -> i32 {
        self.history_length.unwrap_or(-1)
    }
    pub fn set_history_interval(&mut self, interval: i32) {
        self.history_interval = Some(interval.max(MIN_HISTORY_INTERVAL));
        if let Some(length) = self.history_length {
            self.set_history_length(length);
        }
    }
    pub fn set_history_length(&mut self, length: i32) {
        let interval = *self.history_interval.get_or_insert(MIN_HISTORY_INTERVAL);
        let maximum = if self.bypass_maximum {
            i32::MAX
        } else {
            interval.saturating_mul(MAX_HISTORY_FRAMES as i32)
        };
        let length = length.clamp(interval, maximum);
        self.history_length = Some(length);
        self.manager.resize_history((length / interval) as usize);
    }
    pub fn set_history_bypass_maximum(&mut self, value: bool) {
        self.bypass_maximum = value;
        if let Some(length) = self.history_length {
            self.set_history_length(length);
        }
    }
    pub fn reset(&mut self) {
        self.manager.needs_reset = true;
    }
    pub fn generate_report(
        &mut self,
        sender: Option<Box<dyn TimingsAudience>>,
        console: impl FnOnce() -> Box<dyn TimingsAudience>,
    ) {
        self.reports.push(sender.unwrap_or_else(console));
    }
    pub fn take_report_requests(&mut self) -> Vec<Box<dyn TimingsAudience>> {
        std::mem::take(&mut self.reports)
    }
}

pub struct TimedEventExecutor<F> {
    executor: F,
    timing: Arc<TimingHandler>,
}

impl<F> TimedEventExecutor<F> {
    pub fn new(
        timings: &mut Timings,
        plugin: &str,
        declaring_type: &str,
        event: &str,
        executor: F,
    ) -> Self {
        let prefix = if event == "BlockPhysicsEvent" {
            "## "
        } else {
            ""
        };
        let timing = timings
            .manager
            .plugin_timing(plugin, format!("{prefix}Event: {declaring_type} ({event})"));
        Self { executor, timing }
    }
    pub fn timing(&self) -> &TimingHandler {
        &self.timing
    }
    pub fn execute<L, E, R>(&mut self, listener: &mut L, event: &mut E) -> R
    where
        F: FnMut(&mut L, &mut E) -> R,
    {
        (self.executor)(listener, event)
    }
}

pub struct TimingsCommand;

impl TimingsCommand {
    pub const PERMISSION: &str = "bukkit.command.timings";
    pub const SUBCOMMANDS: &[&str] =
        &["report", "reset", "on", "off", "paste", "verbon", "verboff"];

    pub fn execute(
        has_permission: bool,
        sender: &mut impl TimingsAudience,
        _args: &[&str],
    ) -> bool {
        if has_permission {
            sender.send_message(DEPRECATION_MESSAGE);
        }
        true
    }
    pub fn tab_complete(args: &[&str]) -> Vec<&'static str> {
        let [prefix] = args else {
            return Vec::new();
        };
        let prefix = prefix.to_ascii_lowercase();
        Self::SUBCOMMANDS
            .iter()
            .copied()
            .filter(|name| name.starts_with(&prefix))
            .collect()
    }
}

/// Canvas delegates the independent `/spark` command to the installed profiler.
pub trait SparkProfiler<S> {
    fn enabled(&self) -> bool;
    fn execute(&mut self, sender: &mut S, args: &[&str]);
    fn tab_complete(&self, sender: &S, args: &[&str]) -> Vec<String>;
    fn tick_start(&mut self);
    fn tick_end(&mut self, duration_millis: f64);
}

pub struct SparkCommand;

impl SparkCommand {
    pub fn execute<S: TimingsAudience>(
        profiler: &mut impl SparkProfiler<S>,
        sender: &mut S,
        args: &[&str],
    ) -> bool {
        if profiler.enabled() {
            profiler.execute(sender, args);
        } else {
            sender.send_message("The spark profiler is currently disabled.");
        }
        true
    }
    pub fn tab_complete<S>(
        profiler: &impl SparkProfiler<S>,
        sender: &S,
        args: &[&str],
    ) -> Vec<String> {
        if profiler.enabled() {
            profiler.tab_complete(sender, args)
        } else {
            Vec::new()
        }
    }
}

#[derive(Default)]
struct RecordedHandler {
    data: TimingData,
    children: BTreeMap<u64, TimingData>,
}

#[derive(Clone, Copy)]
struct ActiveTiming {
    id: u64,
    group: Option<u64>,
    start: u64,
}

/// Explicit recorder for historical TimingData consumers. Canvas's public
/// handlers stay inert. A recorder uses the host's monotonic clock.
pub struct TimingRecorder {
    handlers: BTreeMap<u64, RecordedHandler>,
    groups: BTreeMap<u64, Option<u64>>,
    active: Vec<ActiveTiming>,
    verbose: bool,
}

impl TimingRecorder {
    pub fn new(verbose: bool) -> Self {
        Self {
            handlers: BTreeMap::new(),
            groups: BTreeMap::new(),
            active: Vec::new(),
            verbose,
        }
    }
    pub fn register(&mut self, manager: &TimingsManager) {
        self.groups.extend(
            manager
                .handlers
                .values()
                .map(|handler| (handler.id, handler.group_handler)),
        );
    }
    pub fn start(&mut self, handler: &TimingHandler, now_nanos: u64, primary_thread: bool) -> bool {
        if !primary_thread || (handler.identifier.verbose() && !self.verbose) {
            return false;
        }
        self.groups.insert(handler.id, handler.group_handler);
        self.active.push(ActiveTiming {
            id: handler.id,
            group: handler.group_handler,
            start: now_nanos,
        });
        true
    }
    pub fn stop(&mut self, handler: &TimingHandler, now_nanos: u64, primary_thread: bool) -> bool {
        if !primary_thread {
            return false;
        }
        let Some(position) = self
            .active
            .iter()
            .rposition(|active| active.id == handler.id)
        else {
            return false;
        };
        let sample = self.active[position];
        self.active.truncate(position);
        if !self.active.iter().any(|active| active.id == sample.id) {
            let parent = self.active.last().map(|parent| parent.id);
            let elapsed = now_nanos.saturating_sub(sample.start).min(i64::MAX as u64) as i64;
            self.record(sample.id, sample.group, parent, elapsed);
        }
        true
    }
    fn record(&mut self, mut id: u64, mut group: Option<u64>, parent: Option<u64>, elapsed: i64) {
        loop {
            self.handlers.entry(id).or_default().data.record(elapsed);
            if let Some(parent) = parent {
                self.handlers
                    .entry(parent)
                    .or_default()
                    .children
                    .entry(id)
                    .or_default()
                    .record(elapsed);
            }
            let Some(owner) = group.filter(|&owner| owner < id) else {
                break;
            };
            self.handlers
                .entry(owner)
                .or_default()
                .children
                .entry(id)
                .or_default()
                .record(elapsed);
            id = owner;
            group = self.groups.get(&owner).copied().flatten();
        }
    }
    pub fn process_tick(&mut self, violated: bool) {
        for (id, record) in &mut self.handlers {
            if self.active.iter().any(|active| active.id == *id)
                || record.data.current_tick_count() == 0
            {
                continue;
            }
            record.data.process_tick(violated);
            for child in record.children.values_mut() {
                child.process_tick(violated);
            }
        }
        self.active.clear();
    }
    pub fn entries(&self) -> impl Iterator<Item = TimingHistoryEntry> + '_ {
        self.handlers
            .iter()
            .map(|(&id, record)| TimingHistoryEntry {
                id,
                data: record.data.snapshot(),
                children: record
                    .children
                    .iter()
                    .map(|(&id, data)| (id, data.snapshot()))
                    .collect(),
            })
    }
    pub fn reset(&mut self) {
        self.active.clear();
        self.handlers.clear();
    }
}

//! Recording lifecycle and sampler discovery for tick profiling.
use super::storage::{Deviations, MetricsPersister, RecordedDeviation};
use super::{
    MetricCategory, MetricId, MetricSampler, MetricsRegistry, MetricsSamplerProvider,
    SamplingPhase, ValueIncreasedByPercentage,
};
use crate::profiling::{
    ActiveProfiler, ContinuousProfiler, EmptyProfileResults, Filler, InactiveProfiler, NanoSource,
    ProfileCollector, ProfileResults, TickSource, combine,
};
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::path::PathBuf;
use std::sync::{
    Arc, LazyLock, Mutex, RwLock,
    atomic::{AtomicI32, Ordering},
};
use std::time::SystemTime;

pub trait MetricsRecorder {
    fn end(&mut self);
    fn cancel(&mut self);
    fn start_tick(&mut self);
    fn sample_during_extract(&mut self);
    fn end_tick(&mut self);
    fn is_recording(&self) -> bool;
    fn profiler(&self) -> Filler;
}

pub struct InactiveMetricsRecorder;

impl MetricsRecorder for InactiveMetricsRecorder {
    fn end(&mut self) {}
    fn cancel(&mut self) {}
    fn start_tick(&mut self) {}
    fn sample_during_extract(&mut self) {}
    fn end_tick(&mut self) {}
    fn is_recording(&self) -> bool {
        false
    }
    fn profiler(&self) -> Filler {
        InactiveProfiler::filler()
    }
}

#[derive(Clone, Default)]
pub struct CollectorSource(Arc<RwLock<Option<Arc<ActiveProfiler>>>>);

impl CollectorSource {
    pub fn get(&self) -> Option<Arc<ActiveProfiler>> {
        self.0.read().unwrap().clone()
    }
    fn replace(&self, profiler: Option<Arc<ActiveProfiler>>) {
        *self.0.write().unwrap() = profiler;
    }
}

pub type IoTask = Box<dyn FnOnce() + Send>;
pub type IoExecutor = Box<dyn FnMut(IoTask) + Send>;
pub type ProfileEndCallback = Box<dyn FnMut(Arc<dyn ProfileResults>) + Send>;
pub type ReportCallback = Box<dyn FnOnce(io::Result<PathBuf>) + Send>;
type GlobalCallback = Arc<dyn Fn(&std::path::Path) + Send + Sync>;

static GLOBAL_COMPLETION: LazyLock<RwLock<Option<GlobalCallback>>> = LazyLock::new(RwLock::default);

pub struct ActiveMetricsRecorder<P: MetricsSamplerProvider> {
    provider: P,
    real_time: NanoSource,
    ticks: Arc<AtomicI32>,
    tick_source: TickSource,
    deadline_nanos: i64,
    task_profiler: ContinuousProfiler,
    single_tick: CollectorSource,
    samplers: BTreeMap<MetricId, MetricSampler>,
    deviations: Deviations,
    end_requested: bool,
    persister: MetricsPersister,
    io_executor: IoExecutor,
    on_profiling_end: ProfileEndCallback,
    on_report_finished: Option<ReportCallback>,
    global_completion: Option<GlobalCallback>,
}

impl<P: MetricsSamplerProvider> ActiveMetricsRecorder<P> {
    pub const PROFILING_MAX_DURATION_SECONDS: i64 = 10;

    pub fn create_started(
        provider: P,
        real_time: NanoSource,
        io_executor: IoExecutor,
        persister: MetricsPersister,
        on_profiling_end: ProfileEndCallback,
        on_report_finished: ReportCallback,
    ) -> Self {
        let ticks = Arc::new(AtomicI32::new(0));
        let tick_counter = ticks.clone();
        let tick_source: TickSource = Arc::new(move || tick_counter.load(Ordering::Relaxed));
        let mut task_profiler =
            ContinuousProfiler::new(real_time.clone(), tick_source.clone(), Arc::new(|| false));
        let deadline_nanos =
            real_time().wrapping_add(Self::PROFILING_MAX_DURATION_SECONDS * 1_000_000_000);
        let single_tick = CollectorSource::default();
        single_tick.replace(Some(Arc::new(ActiveProfiler::new(
            real_time.clone(),
            tick_source.clone(),
            Arc::new(|| true),
        ))));
        task_profiler.enable();

        Self {
            provider,
            real_time,
            ticks,
            tick_source,
            deadline_nanos,
            task_profiler,
            single_tick,
            samplers: BTreeMap::new(),
            deviations: BTreeMap::new(),
            end_requested: false,
            persister,
            io_executor,
            on_profiling_end,
            on_report_finished: Some(on_report_finished),
            global_completion: GLOBAL_COMPLETION.read().unwrap().clone(),
        }
    }

    pub fn deviations(&self) -> &Deviations {
        &self.deviations
    }
    pub fn current_tick(&self) -> i32 {
        (self.tick_source)()
    }

    fn verify_started(&self) {
        assert!(self.is_recording(), "Not started!");
    }

    fn sample(&mut self, phase: SamplingPhase) {
        self.verify_started();
        let tick = self.current_tick();
        if tick == 0 {
            return;
        }
        for sampler in self
            .samplers
            .values_mut()
            .filter(|sampler| sampler.sampling_phase() == phase)
        {
            sampler.on_end_tick(tick);
            if sampler.triggers_threshold() {
                let profile = self
                    .single_tick
                    .get()
                    .map_or_else(|| InactiveProfiler.results(), |profiler| profiler.results());
                self.deviations
                    .entry(sampler.id().clone())
                    .or_default()
                    .push(RecordedDeviation {
                        timestamp: SystemTime::now(),
                        tick,
                        profiler_result_at_tick: profile,
                    });
            }
        }
    }
}

pub fn register_global_completion_callback(callback: Option<GlobalCallback>) {
    *GLOBAL_COMPLETION.write().unwrap() = callback;
}

impl<P: MetricsSamplerProvider> MetricsRecorder for ActiveMetricsRecorder<P> {
    fn end(&mut self) {
        if self.is_recording() {
            self.end_requested = true;
        }
    }

    fn cancel(&mut self) {
        if !self.is_recording() {
            return;
        }
        self.single_tick.replace(None);
        self.task_profiler.disable();
        for (_, mut sampler) in std::mem::take(&mut self.samplers) {
            sampler.on_finished();
        }
        self.deviations.clear();
        (self.on_profiling_end)(Arc::new(EmptyProfileResults));
    }

    fn start_tick(&mut self) {
        self.verify_started();
        for sampler in self.provider.samplers(&self.single_tick) {
            self.samplers.entry(sampler.id().clone()).or_insert(sampler);
        }
        for sampler in self.samplers.values_mut() {
            sampler.on_start_tick();
        }
        self.ticks.fetch_add(1, Ordering::Relaxed);
    }

    fn sample_during_extract(&mut self) {
        self.sample(SamplingPhase::Extract);
    }

    fn end_tick(&mut self) {
        self.sample(SamplingPhase::EndTick);
        if !self.end_requested && (self.real_time)() <= self.deadline_nanos {
            self.single_tick.replace(Some(Arc::new(ActiveProfiler::new(
                self.real_time.clone(),
                self.tick_source.clone(),
                Arc::new(|| true),
            ))));
            return;
        }

        let results: Arc<dyn ProfileResults> = self.task_profiler.results().into();
        self.single_tick.replace(None);
        self.task_profiler.disable();
        let mut samplers: Vec<_> = std::mem::take(&mut self.samplers).into_values().collect();
        let deviations = std::mem::take(&mut self.deviations);
        let persister = self.persister.clone();
        let on_finished = self.on_report_finished.take();
        let global = self.global_completion.take();
        (self.on_profiling_end)(results.clone());
        (self.io_executor)(Box::new(move || {
            let report = persister.save_reports(&mut samplers, &deviations, &*results);
            for mut sampler in samplers {
                sampler.on_finished();
            }
            if let Some(on_finished) = on_finished {
                on_finished(
                    report
                        .as_ref()
                        .map(Clone::clone)
                        .map_err(|error| io::Error::new(error.kind(), error.to_string())),
                );
            }
            if let (Ok(path), Some(global)) = (report, global) {
                global(&path);
            }
        }));
    }

    fn is_recording(&self) -> bool {
        self.task_profiler.is_enabled()
    }

    fn profiler(&self) -> Filler {
        let single_tick = self
            .single_tick
            .get()
            .map_or_else(InactiveProfiler::filler, |profiler| profiler);
        combine(self.task_profiler.filler(), single_tick)
    }
}

#[derive(Default)]
pub struct ProfilerSamplerAdapter {
    previous_names: BTreeSet<String>,
}

impl ProfilerSamplerAdapter {
    pub fn new_samplers_found_in_profiler(
        &mut self,
        profiler: &CollectorSource,
    ) -> Vec<MetricSampler> {
        let paths = profiler
            .get()
            .map_or_else(Vec::new, |profile| profile.charted_paths());
        let result: Vec<_> = paths
            .into_iter()
            .filter(|(path, _)| !self.previous_names.contains(path))
            .map(|(path, category)| {
                let profiler = profiler.clone();
                MetricSampler::create(path.clone(), category, move || {
                    profiler
                        .get()
                        .and_then(|profiler| profiler.entry(&path))
                        .map_or(0.0, |entry| entry.max_duration as f64 / 1_000_000.0)
                })
            })
            .collect();
        self.previous_names
            .extend(result.iter().map(|sampler| sampler.id().name.clone()));
        result
    }
}

pub struct ServerMetricsSamplersProvider {
    initial: Vec<MetricSampler>,
    adapter: ProfilerSamplerAdapter,
}

impl ServerMetricsSamplersProvider {
    pub fn new(clock: NanoSource, dedicated: bool) -> Self {
        let mut initial = vec![Self::tick_time_sampler(clock)];
        if dedicated {
            initial.extend(Self::runtime_independent_samplers());
        }
        Self {
            initial,
            adapter: ProfilerSamplerAdapter::default(),
        }
    }

    pub fn tick_time_sampler(clock: NanoSource) -> MetricSampler {
        let start = Arc::new(Mutex::new(None::<i64>));
        let sampled_start = start.clone();
        let end_clock = clock.clone();
        MetricSampler::builder("ticktime", MetricCategory::TickLoop, move || {
            sampled_start
                .lock()
                .unwrap()
                .take()
                .map_or(0.0, |start| end_clock().wrapping_sub(start) as f64)
        })
        .with_before_tick(move || {
            let mut start = start.lock().unwrap();
            assert!(start.is_none(), "tick stopwatch already running");
            *start = Some(clock());
        })
        .with_threshold_alert(ValueIncreasedByPercentage::new(2.0))
        .build()
    }

    pub fn runtime_independent_samplers() -> Vec<MetricSampler> {
        let mut samplers = MetricsRegistry::instance().registered_samplers();
        if let Some(stats) = CpuStats::new() {
            let count = stats.previous.len();
            let stats = Arc::new(Mutex::new(stats));
            for cpu in 0..count {
                let stats = stats.clone();
                samplers.push(MetricSampler::create(
                    format!("cpu#{cpu}"),
                    MetricCategory::Cpu,
                    move || stats.lock().unwrap().load_for_cpu(cpu),
                ));
            }
        }
        samplers
    }

    /// Provides the heap metric from the runtime that owns it.
    pub fn with_heap_bytes(mut self, mut used_bytes: impl FnMut() -> u64 + Send + 'static) -> Self {
        self.initial.push(MetricSampler::create(
            "heap MiB",
            MetricCategory::Jvm,
            move || used_bytes() as f64 / 1_048_576.0,
        ));
        self
    }
}

impl MetricsSamplerProvider for ServerMetricsSamplersProvider {
    fn samplers(&mut self, profiler: &CollectorSource) -> Vec<MetricSampler> {
        let mut result = std::mem::take(&mut self.initial);
        result.extend(self.adapter.new_samplers_found_in_profiler(profiler));
        result
    }
}

struct CpuStats {
    previous: Vec<(u64, u64)>,
    loads: Vec<f64>,
    last_poll: std::time::Instant,
}

impl CpuStats {
    fn new() -> Option<Self> {
        let previous = Self::read()?;
        let loads = vec![0.0; previous.len()];
        Some(Self {
            previous,
            loads,
            last_poll: std::time::Instant::now(),
        })
    }

    fn read() -> Option<Vec<(u64, u64)>> {
        let text = std::fs::read_to_string("/proc/stat").ok()?;
        let values = text
            .lines()
            .filter_map(|line| {
                let mut fields = line.split_whitespace();
                let index = fields.next()?.strip_prefix("cpu")?.parse::<usize>().ok()?;
                let times: Vec<u64> = fields
                    .take(8)
                    .map(str::parse)
                    .collect::<Result<_, _>>()
                    .ok()?;
                let idle = *times.get(3)? + times.get(4).copied().unwrap_or(0);
                Some((index, (times.iter().sum(), idle)))
            })
            .collect::<BTreeMap<_, _>>();
        if values.is_empty() {
            return None;
        }
        Some(values.into_values().collect())
    }

    fn load_for_cpu(&mut self, cpu: usize) -> f64 {
        if self.last_poll.elapsed().as_millis() > 501
            && let Some(current) = Self::read()
        {
            for ((load, &(old_total, old_idle)), &(total, idle)) in
                self.loads.iter_mut().zip(&self.previous).zip(&current)
            {
                let span = total.saturating_sub(old_total);
                let idle = idle.saturating_sub(old_idle);
                *load = if span == 0 {
                    0.0
                } else {
                    span.saturating_sub(idle) as f64 / span as f64 * 100.0
                };
            }
            self.previous = current;
            self.last_poll = std::time::Instant::now();
        }
        self.loads[cpu]
    }
}

//! Tick metric sampling and registered runtime measurements.
pub mod recorder;
pub mod storage;

pub use recorder::{
    ActiveMetricsRecorder, CollectorSource, InactiveMetricsRecorder, MetricsRecorder,
    ProfilerSamplerAdapter, ServerMetricsSamplersProvider,
};
pub use storage::{MetricsPersister, RecordedDeviation};

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, Mutex, Weak};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd, Hash)]
pub enum MetricCategory {
    PathFinding,
    EventLoops,
    ConsecutiveExecutors,
    TickLoop,
    Jvm,
    ChunkRendering,
    ChunkRenderingDispatching,
    Cpu,
    Gpu,
}

impl MetricCategory {
    pub const fn description(self) -> &'static str {
        match self {
            Self::PathFinding => "pathfinding",
            Self::EventLoops => "event-loops",
            Self::ConsecutiveExecutors => "consecutive-executors",
            Self::TickLoop => "ticking",
            Self::Jvm => "jvm",
            Self::ChunkRendering => "chunk rendering",
            Self::ChunkRenderingDispatching => "chunk rendering dispatching",
            Self::Cpu => "cpu",
            Self::Gpu => "gpu",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SamplingPhase {
    Extract,
    #[default]
    EndTick,
}

pub trait ThresholdTest: Send {
    fn test(&mut self, value: f64) -> bool;
}

impl<F: FnMut(f64) -> bool + Send> ThresholdTest for F {
    fn test(&mut self, value: f64) -> bool {
        self(value)
    }
}

pub struct ValueIncreasedByPercentage {
    threshold: f32,
    previous: f64,
}

impl ValueIncreasedByPercentage {
    const UNSET: f64 = f64::from_bits(1);

    pub fn new(threshold: f32) -> Self {
        Self {
            threshold,
            previous: Self::UNSET,
        }
    }
}

impl ThresholdTest for ValueIncreasedByPercentage {
    fn test(&mut self, value: f64) -> bool {
        let result = self.previous != Self::UNSET
            && value > self.previous
            && (value - self.previous) / self.previous >= f64::from(self.threshold);
        self.previous = value;
        result
    }
}

#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct MetricId {
    pub name: String,
    pub category: MetricCategory,
}

pub struct MetricSampler {
    id: MetricId,
    phase: SamplingPhase,
    sample: Box<dyn FnMut() -> f64 + Send>,
    before_tick: Option<Box<dyn FnMut() + Send>>,
    threshold: Option<Box<dyn ThresholdTest>>,
    samples: Vec<(i32, f64)>,
    current_value: f64,
    running: bool,
}

impl MetricSampler {
    pub fn create(
        name: impl Into<String>,
        category: MetricCategory,
        sample: impl FnMut() -> f64 + Send + 'static,
    ) -> Self {
        Self::builder(name, category, sample).build()
    }

    pub fn create_extract_sampler(
        name: impl Into<String>,
        category: MetricCategory,
        sample: impl FnMut() -> f64 + Send + 'static,
    ) -> Self {
        Self::builder(name, category, sample)
            .with_sampling_phase(SamplingPhase::Extract)
            .build()
    }

    pub fn builder(
        name: impl Into<String>,
        category: MetricCategory,
        sample: impl FnMut() -> f64 + Send + 'static,
    ) -> MetricSamplerBuilder {
        MetricSamplerBuilder(Self {
            id: MetricId {
                name: name.into(),
                category,
            },
            phase: SamplingPhase::default(),
            sample: Box::new(sample),
            before_tick: None,
            threshold: None,
            samples: Vec::new(),
            current_value: 0.0,
            running: true,
        })
    }

    pub fn id(&self) -> &MetricId {
        &self.id
    }
    pub fn sampling_phase(&self) -> SamplingPhase {
        self.phase
    }

    pub fn on_start_tick(&mut self) {
        assert!(self.running, "Not running");
        if let Some(before) = &mut self.before_tick {
            before();
        }
    }

    pub fn on_end_tick(&mut self, tick: i32) {
        self.verify_running();
        self.current_value = (self.sample)();
        self.samples.push((tick, self.current_value));
    }

    pub fn triggers_threshold(&mut self) -> bool {
        self.threshold
            .as_mut()
            .is_some_and(|threshold| threshold.test(self.current_value))
    }

    pub fn on_finished(&mut self) {
        self.verify_running();
        self.running = false;
        self.samples = Vec::new();
    }

    fn verify_running(&self) {
        assert!(
            self.running,
            "Sampler for metric {} not started!",
            self.id.name
        );
    }

    pub fn result(&mut self) -> SamplerResult {
        let mut result = SamplerResult::default();
        for (tick, value) in self.samples.drain(..) {
            if result.first_tick == i32::MIN {
                result.first_tick = tick;
            }
            result.last_tick = tick;
            result.recording.insert(tick, value);
        }
        result
    }
}

pub struct MetricSamplerBuilder(MetricSampler);

impl MetricSamplerBuilder {
    pub fn with_before_tick(mut self, before: impl FnMut() + Send + 'static) -> Self {
        self.0.before_tick = Some(Box::new(before));
        self
    }
    pub fn with_threshold_alert(mut self, threshold: impl ThresholdTest + 'static) -> Self {
        self.0.threshold = Some(Box::new(threshold));
        self
    }
    pub fn with_sampling_phase(mut self, phase: SamplingPhase) -> Self {
        self.0.phase = phase;
        self
    }
    pub fn build(self) -> MetricSampler {
        self.0
    }
}

#[derive(Debug)]
pub struct SamplerResult {
    pub first_tick: i32,
    pub last_tick: i32,
    recording: BTreeMap<i32, f64>,
}

impl Default for SamplerResult {
    fn default() -> Self {
        Self {
            first_tick: i32::MIN,
            last_tick: i32::MIN,
            recording: BTreeMap::new(),
        }
    }
}

impl SamplerResult {
    pub fn value_at_tick(&self, tick: i32) -> f64 {
        self.recording.get(&tick).copied().unwrap_or(0.0)
    }
    pub fn is_empty(&self) -> bool {
        self.recording.is_empty()
    }
}

pub trait ProfilerMeasured: Send + Sync {
    fn profiled_metrics(&self) -> Vec<MetricSampler>;
}

#[derive(Default)]
pub struct MetricsRegistry {
    entries: Mutex<Vec<Weak<dyn ProfilerMeasured>>>,
}

impl MetricsRegistry {
    pub fn instance() -> &'static Self {
        static REGISTRY: LazyLock<MetricsRegistry> = LazyLock::new(MetricsRegistry::default);
        &REGISTRY
    }

    pub fn add(&self, measured: &Arc<dyn ProfilerMeasured>) {
        let weak = Arc::downgrade(measured);
        let mut entries = self.entries.lock().unwrap();
        if !entries.iter().any(|entry| entry.ptr_eq(&weak)) {
            entries.push(weak);
        }
    }

    pub fn registered_samplers(&self) -> Vec<MetricSampler> {
        let measurements = {
            let mut entries = self.entries.lock().unwrap();
            let measurements: Vec<_> = entries.iter().filter_map(Weak::upgrade).collect();
            entries.retain(|entry| entry.strong_count() > 0);
            measurements
        };
        let mut by_name = BTreeMap::<String, Vec<MetricSampler>>::new();
        for measured in measurements {
            for sampler in measured.profiled_metrics() {
                by_name
                    .entry(sampler.id.name.clone())
                    .or_default()
                    .push(sampler);
            }
        }
        by_name
            .into_iter()
            .map(|(name, mut delegates)| {
                if delegates.len() == 1 {
                    return delegates.pop().unwrap();
                }
                let category = delegates[0].id.category;
                let delegates = Arc::new(Mutex::new(delegates));
                let sources = delegates.clone();
                let start = delegates.clone();
                MetricSampler::builder(name, category, move || {
                    let mut delegates = sources.lock().unwrap();
                    let sum: f64 = delegates
                        .iter_mut()
                        .map(|delegate| (delegate.sample)())
                        .sum();
                    sum / delegates.len() as f64
                })
                .with_before_tick(move || {
                    for delegate in start.lock().unwrap().iter_mut() {
                        delegate.on_start_tick();
                    }
                })
                .with_threshold_alert(move |value| {
                    delegates.lock().unwrap().iter_mut().any(|delegate| {
                        delegate
                            .threshold
                            .as_mut()
                            .is_some_and(|threshold| threshold.test(value))
                    })
                })
                .build()
            })
            .collect()
    }
}

/// Supplies samplers to add to the recorder's existing set at the start of a tick.
pub trait MetricsSamplerProvider {
    fn samplers(&mut self, single_tick_profiler: &recorder::CollectorSource) -> Vec<MetricSampler>;
}

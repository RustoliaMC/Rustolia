use super::metrics::MetricCategory;
use super::time::{monotonic_nanos, tick_date};
use super::{
    EmptyProfileResults, FilledProfileResults, PATH_SEPARATOR, ProfileResults, ProfilerPathEntry,
};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::io;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicI32, Ordering},
};
use std::time::SystemTime;

pub const ROOT: &str = "root";
pub type NanoSource = Arc<dyn Fn() -> i64 + Send + Sync>;
pub type TickSource = Arc<dyn Fn() -> i32 + Send + Sync>;
pub type WarningSuppression = Arc<dyn Fn() -> bool + Send + Sync>;
pub type Filler = Arc<dyn ProfilerFiller>;

pub trait ProfilerFiller: Send + Sync {
    fn start_tick(&self) {}
    fn end_tick(&self) {}
    fn push(&self, _name: &str) {}
    fn pop(&self) {}
    fn pop_push(&self, name: &str) {
        self.pop();
        self.push(name);
    }
    fn mark_for_charting(&self, _category: MetricCategory) {}
    fn increment_counter(&self, _name: &str, _amount: i32) {}
    fn push_lazy(&self, name: &dyn Fn() -> String) {
        if !self.is_inactive() {
            self.push(&name());
        }
    }
    fn pop_push_lazy(&self, name: &dyn Fn() -> String) {
        self.pop();
        self.push_lazy(name);
    }
    fn increment_counter_lazy(&self, name: &dyn Fn() -> String, amount: i32) {
        if !self.is_inactive() {
            self.increment_counter(&name(), amount);
        }
    }
    fn add_zone_text(&self, _text: &str) {}
    fn add_zone_value(&self, _value: i64) {}
    fn set_zone_color(&self, _color: i32) {}
    fn is_inactive(&self) -> bool {
        false
    }
}

impl dyn ProfilerFiller {
    pub fn zone(self: &Arc<Self>, name: &str) -> Zone {
        if self.is_inactive() {
            return Zone::default();
        }
        self.push(name);
        Zone {
            filler: Some(self.clone()),
            thread_bound: PhantomData,
        }
    }

    pub fn zone_lazy(self: &Arc<Self>, name: &dyn Fn() -> String) -> Zone {
        if self.is_inactive() {
            return Zone::default();
        }
        self.push_lazy(name);
        Zone {
            filler: Some(self.clone()),
            thread_bound: PhantomData,
        }
    }
}

#[derive(Default)]
#[must_use]
pub struct Zone {
    filler: Option<Filler>,
    thread_bound: PhantomData<Rc<()>>,
}

impl Zone {
    pub fn add_text(&self, text: &str) -> &Self {
        if let Some(filler) = &self.filler {
            filler.add_zone_text(text);
        }
        self
    }

    pub fn add_text_lazy(&self, text: impl FnOnce() -> String) -> &Self {
        if let Some(filler) = &self.filler {
            filler.add_zone_text(&text());
        }
        self
    }

    pub fn add_value(&self, value: i64) -> &Self {
        if let Some(filler) = &self.filler {
            filler.add_zone_value(value);
        }
        self
    }

    pub fn set_color(&self, color: i32) -> &Self {
        if let Some(filler) = &self.filler {
            filler.set_zone_color(color);
        }
        self
    }

    pub fn close(self) {}
}

impl Drop for Zone {
    fn drop(&mut self) {
        if let Some(filler) = &self.filler {
            filler.pop();
        }
    }
}

pub fn combine(first: Filler, second: Filler) -> Filler {
    if first.is_inactive() {
        return second;
    }
    if second.is_inactive() {
        return first;
    }
    Arc::new(CombinedProfileFiller(first, second))
}

struct CombinedProfileFiller(Filler, Filler);

impl ProfilerFiller for CombinedProfileFiller {
    fn start_tick(&self) {
        self.0.start_tick();
        self.1.start_tick();
    }
    fn end_tick(&self) {
        self.0.end_tick();
        self.1.end_tick();
    }
    fn push(&self, name: &str) {
        self.0.push(name);
        self.1.push(name);
    }
    fn pop(&self) {
        self.0.pop();
        self.1.pop();
    }
    fn pop_push(&self, name: &str) {
        self.0.pop_push(name);
        self.1.pop_push(name);
    }
    fn push_lazy(&self, name: &dyn Fn() -> String) {
        self.0.push_lazy(name);
        self.1.push_lazy(name);
    }
    fn pop_push_lazy(&self, name: &dyn Fn() -> String) {
        self.0.pop_push_lazy(name);
        self.1.pop_push_lazy(name);
    }
    fn mark_for_charting(&self, category: MetricCategory) {
        self.0.mark_for_charting(category);
        self.1.mark_for_charting(category);
    }
    fn increment_counter(&self, name: &str, amount: i32) {
        self.0.increment_counter(name, amount);
        self.1.increment_counter(name, amount);
    }
    fn increment_counter_lazy(&self, name: &dyn Fn() -> String, amount: i32) {
        self.0.increment_counter_lazy(name, amount);
        self.1.increment_counter_lazy(name, amount);
    }
    fn add_zone_text(&self, text: &str) {
        self.0.add_zone_text(text);
        self.1.add_zone_text(text);
    }
    fn add_zone_value(&self, value: i64) {
        self.0.add_zone_value(value);
        self.1.add_zone_value(value);
    }
    fn set_zone_color(&self, color: i32) {
        self.0.set_zone_color(color);
        self.1.set_zone_color(color);
    }
}

thread_local! {
    static ACTIVE: RefCell<Option<Filler>> = RefCell::default();
    static TRACY: RefCell<Option<Filler>> = RefCell::default();
}

pub struct Profiler;

impl Profiler {
    pub fn get() -> Filler {
        ACTIVE
            .with(|active| active.borrow().clone())
            .unwrap_or_else(Self::default_filler)
    }

    fn default_filler() -> Filler {
        TRACY
            .with(|tracy| tracy.borrow().clone())
            .unwrap_or_else(InactiveProfiler::filler)
    }

    /// Installs a Tracy adapter for the current thread.
    pub fn set_tracy(filler: Option<TracyZoneFiller>) {
        TRACY.with(|tracy| *tracy.borrow_mut() = filler.map(|f| Arc::new(f) as Filler));
    }

    pub fn use_filler(filler: Filler) -> Scope {
        let mut scope = Scope {
            active: false,
            thread_bound: PhantomData,
        };
        if !filler.is_inactive() {
            assert!(
                ACTIVE.with(|active| active.borrow().is_none()),
                "Profiler is already active"
            );
            let filler = combine(Self::default_filler(), filler);
            ACTIVE.with(|active| *active.borrow_mut() = Some(filler.clone()));
            scope.active = true;
            filler.start_tick();
        }
        scope
    }
}

#[must_use]
pub struct Scope {
    active: bool,
    thread_bound: PhantomData<Rc<()>>,
}

impl Drop for Scope {
    fn drop(&mut self) {
        if self.active {
            let filler = ACTIVE.with(|active| active.borrow_mut().take());
            if let Some(filler) = filler {
                filler.end_tick();
            }
        }
    }
}

pub trait ProfileCollector: ProfilerFiller {
    fn results(&self) -> Box<dyn ProfileResults>;
    fn entry(&self, path: &str) -> Option<ProfilerPathEntry>;
    fn charted_paths(&self) -> Vec<(String, MetricCategory)>;
}

#[derive(Default)]
struct ActiveState {
    started: bool,
    stack: Vec<(String, i64)>,
    entries: BTreeMap<String, ProfilerPathEntry>,
    charted: BTreeSet<(String, MetricCategory)>,
}

impl ActiveState {
    fn path(&self) -> &str {
        self.stack.last().map_or("", |(path, _)| path)
    }
}

pub struct ActiveProfiler {
    state: Mutex<ActiveState>,
    real_time: NanoSource,
    section_time: NanoSource,
    tick_time: TickSource,
    suppress_warnings: WarningSuppression,
    start_nanos: i64,
    start_ticks: i32,
}

impl ActiveProfiler {
    pub fn new(
        real_time: NanoSource,
        tick_time: TickSource,
        suppress_warnings: WarningSuppression,
    ) -> Self {
        Self::with_section_clock(
            real_time,
            tick_time,
            suppress_warnings,
            Arc::new(monotonic_nanos),
        )
    }

    pub fn with_section_clock(
        real_time: NanoSource,
        tick_time: TickSource,
        suppress_warnings: WarningSuppression,
        section_time: NanoSource,
    ) -> Self {
        Self {
            state: Mutex::default(),
            start_nanos: real_time(),
            start_ticks: tick_time(),
            real_time,
            section_time,
            tick_time,
            suppress_warnings,
        }
    }

    pub fn snapshot(&self) -> FilledProfileResults {
        let entries = self.state.lock().unwrap().entries.clone();
        FilledProfileResults::new(
            entries,
            self.start_nanos,
            self.start_ticks,
            (self.real_time)(),
            (self.tick_time)(),
        )
    }
}

impl ProfilerFiller for ActiveProfiler {
    fn start_tick(&self) {
        let mut state = self.state.lock().unwrap();
        if state.started {
            eprintln!("Profiler tick already started - missing endTick()?");
            return;
        }
        state.started = true;
        state.stack.clear();
        state.stack.push((ROOT.to_owned(), (self.section_time)()));
    }

    fn end_tick(&self) {
        if !self.state.lock().unwrap().started {
            eprintln!("Profiler tick already ended - missing startTick()?");
            return;
        }
        self.pop();
        let mut state = self.state.lock().unwrap();
        state.started = false;
        if !state.stack.is_empty() {
            eprintln!(
                "Profiler tick ended before path was fully popped (remainder: '{}'). Mismatched push/pop?",
                super::demangle_path(state.path())
            );
        }
    }

    fn push(&self, name: &str) {
        let mut state = self.state.lock().unwrap();
        if !state.started {
            eprintln!(
                "Cannot push '{name}' to profiler if profiler tick hasn't started - missing startTick()?"
            );
            return;
        }
        let mut path = state.path().to_owned();
        if !path.is_empty() {
            path.push(PATH_SEPARATOR);
        }
        path.push_str(name);
        state.stack.push((path, (self.section_time)()));
    }

    fn pop(&self) {
        let mut state = self.state.lock().unwrap();
        if !state.started {
            eprintln!(
                "Cannot pop from profiler if profiler tick hasn't started - missing startTick()?"
            );
            return;
        }
        let Some((path, start)) = state.stack.pop() else {
            eprintln!("Tried to pop one too many times! Mismatched push() and pop()?");
            return;
        };
        let elapsed = (self.section_time)().wrapping_sub(start);
        let entry = state.entries.entry(path.clone()).or_default();
        entry.duration = entry.duration.wrapping_add(elapsed);
        entry.count = entry.count.wrapping_add(1);
        entry.max_duration = entry.max_duration.max(elapsed);
        entry.min_duration = entry.min_duration.min(elapsed);
        drop(state);
        if elapsed > 100_000_000 && !(self.suppress_warnings)() {
            eprintln!(
                "Something's taking too long! '{}' took approximately {} ms",
                super::demangle_path(&path),
                elapsed as f64 / 1e6
            );
        }
    }

    fn mark_for_charting(&self, category: MetricCategory) {
        let mut state = self.state.lock().unwrap();
        let path = state.path().to_owned();
        state.charted.insert((path, category));
    }

    fn increment_counter(&self, name: &str, amount: i32) {
        let mut state = self.state.lock().unwrap();
        let path = state.path().to_owned();
        state
            .entries
            .entry(path)
            .or_default()
            .counters
            .add(name, amount as i64);
    }
}

impl ProfileCollector for ActiveProfiler {
    fn results(&self) -> Box<dyn ProfileResults> {
        Box::new(self.snapshot())
    }
    fn entry(&self, path: &str) -> Option<ProfilerPathEntry> {
        self.state.lock().unwrap().entries.get(path).cloned()
    }
    fn charted_paths(&self) -> Vec<(String, MetricCategory)> {
        self.state.lock().unwrap().charted.iter().cloned().collect()
    }
}

pub struct InactiveProfiler;

impl InactiveProfiler {
    pub fn filler() -> Filler {
        static INACTIVE: std::sync::LazyLock<Filler> =
            std::sync::LazyLock::new(|| Arc::new(InactiveProfiler));
        INACTIVE.clone()
    }
}

impl ProfilerFiller for InactiveProfiler {
    fn is_inactive(&self) -> bool {
        true
    }
}

impl ProfileCollector for InactiveProfiler {
    fn results(&self) -> Box<dyn ProfileResults> {
        Box::new(EmptyProfileResults)
    }
    fn entry(&self, _: &str) -> Option<ProfilerPathEntry> {
        None
    }
    fn charted_paths(&self) -> Vec<(String, MetricCategory)> {
        Vec::new()
    }
}

pub struct ContinuousProfiler {
    real_time: NanoSource,
    tick_time: TickSource,
    suppress_warnings: WarningSuppression,
    profiler: Option<Arc<ActiveProfiler>>,
}

impl ContinuousProfiler {
    pub fn new(
        real_time: NanoSource,
        tick_time: TickSource,
        suppress_warnings: WarningSuppression,
    ) -> Self {
        Self {
            real_time,
            tick_time,
            suppress_warnings,
            profiler: None,
        }
    }
    pub fn is_enabled(&self) -> bool {
        self.profiler.is_some()
    }
    pub fn enable(&mut self) {
        self.profiler = Some(Arc::new(ActiveProfiler::new(
            self.real_time.clone(),
            self.tick_time.clone(),
            self.suppress_warnings.clone(),
        )));
    }
    pub fn disable(&mut self) {
        self.profiler = None;
    }
    pub fn filler(&self) -> Filler {
        self.profiler
            .as_ref()
            .map_or_else(InactiveProfiler::filler, |profiler| profiler.clone())
    }
    pub fn results(&self) -> Box<dyn ProfileResults> {
        self.profiler
            .as_ref()
            .map_or_else(|| InactiveProfiler.results(), |profiler| profiler.results())
    }
}

pub struct SingleTickProfiler {
    real_time: NanoSource,
    save_threshold: i64,
    tick: Arc<AtomicI32>,
    location: PathBuf,
    profiler: Option<Arc<ActiveProfiler>>,
}

impl SingleTickProfiler {
    pub fn new(real_time: NanoSource, location: impl AsRef<Path>, save_threshold: i64) -> Self {
        Self::in_directory(real_time, Path::new("debug").join(location), save_threshold)
    }

    pub fn in_directory(real_time: NanoSource, directory: PathBuf, save_threshold: i64) -> Self {
        Self {
            real_time,
            save_threshold,
            tick: Arc::default(),
            location: directory,
            profiler: None,
        }
    }

    pub fn create_tick_profiler(enabled: bool, name: &str, max_tick_nanos: i64) -> Option<Self> {
        enabled.then(|| Self::new(Arc::new(monotonic_nanos), name, max_tick_nanos))
    }

    pub fn start_tick(&mut self) -> Filler {
        let tick = self.tick.clone();
        let profiler = Arc::new(ActiveProfiler::new(
            self.real_time.clone(),
            Arc::new(move || tick.load(Ordering::Relaxed)),
            Arc::new(|| true),
        ));
        self.tick.fetch_add(1, Ordering::Relaxed);
        self.profiler = Some(profiler.clone());
        profiler
    }

    pub fn end_tick(&mut self) -> io::Result<Option<PathBuf>> {
        let Some(profiler) = self.profiler.take() else {
            return Ok(None);
        };
        let results = profiler.snapshot();
        if results.nano_duration() < self.save_threshold {
            return Ok(None);
        }
        let path = self
            .location
            .join(format!("tick-results-{}.txt", tick_date(SystemTime::now())));
        results.write_report(&path)?;
        Ok(Some(path))
    }

    pub fn decorate_filler(filler: Filler, tick_profiler: Option<&mut Self>) -> Filler {
        match tick_profiler {
            Some(profiler) => combine(profiler.start_tick(), filler),
            None => filler,
        }
    }
}

/// Tracy backends receive events on the calling thread.
pub trait TracySink: Send + Sync {
    fn begin_zone(&self, name: &str);
    fn end_zone(&self);
    fn plot(&self, name: &str, value: i32);
    fn add_text(&self, text: &str);
    fn add_value(&self, value: i64);
    fn set_color(&self, color: i32);
}

pub struct TracyZoneFiller {
    sink: Arc<dyn TracySink>,
    thread_name: String,
    depth: Mutex<usize>,
    plots: Mutex<BTreeMap<String, i32>>,
}

impl TracyZoneFiller {
    pub fn new(sink: Arc<dyn TracySink>) -> Self {
        Self {
            sink,
            thread_name: std::thread::current()
                .name()
                .unwrap_or("unnamed")
                .to_owned(),
            depth: Mutex::default(),
            plots: Mutex::default(),
        }
    }

    fn active(&self) {
        assert!(*self.depth.lock().unwrap() > 0, "No active Tracy zone");
    }
}

impl ProfilerFiller for TracyZoneFiller {
    fn push(&self, name: &str) {
        self.sink.begin_zone(name);
        *self.depth.lock().unwrap() += 1;
    }
    fn pop(&self) {
        let mut depth = self.depth.lock().unwrap();
        if *depth == 0 {
            eprintln!("Tried to pop one too many times! Mismatched push() and pop()?");
        } else {
            *depth -= 1;
            drop(depth);
            self.sink.end_zone();
        }
    }
    fn end_tick(&self) {
        let mut plots = self.plots.lock().unwrap();
        for (name, value) in plots.iter_mut() {
            *value = 0;
            self.sink.plot(name, 0);
        }
    }
    fn increment_counter(&self, name: &str, amount: i32) {
        let name = format!("{} {name}", self.thread_name);
        let mut plots = self.plots.lock().unwrap();
        let value = plots.entry(name.clone()).or_default();
        *value = value.wrapping_add(amount);
        self.sink.plot(&name, *value);
    }
    fn add_zone_text(&self, text: &str) {
        self.active();
        self.sink.add_text(text);
    }
    fn add_zone_value(&self, value: i64) {
        self.active();
        self.sink.add_value(value);
    }
    fn set_zone_color(&self, color: i32) {
        self.active();
        self.sink.set_color(color);
    }
}

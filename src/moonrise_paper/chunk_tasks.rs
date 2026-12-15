use super::chunk::{ChunkStatus, ChunkSystemChunkStep, FullChunkStatus};
use super::nearby::ParallelSearchRadiusIteration;
use super::region::Priority;
use super::{ChunkPos, lock};
use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChunkTaskError {
    Cancelled,
    Shutdown,
    GenerationDisabled,
    MissingChunk,
    InvalidRadius,
    InaccessibleStatus,
    MissingTicket,
    Backend(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaskStage {
    New,
    Queued,
    Running,
    Complete,
    Cancelled,
}
type Completion<T> = Box<dyn FnOnce(&Result<T, ChunkTaskError>) + Send>;

pub struct ChunkProgressionTask<T> {
    pub pos: ChunkPos,
    pub target: ChunkStatus,
    stage: TaskStage,
    priority: Priority,
    result: Option<Result<T, ChunkTaskError>>,
    callbacks: Vec<Completion<T>>,
}
impl<T> ChunkProgressionTask<T> {
    pub fn new(pos: ChunkPos, target: ChunkStatus, priority: Priority) -> Self {
        Self {
            pos,
            target,
            stage: TaskStage::New,
            priority,
            result: None,
            callbacks: Vec::new(),
        }
    }
    pub fn stage(&self) -> TaskStage {
        self.stage
    }
    pub fn priority(&self) -> Priority {
        self.priority
    }
    pub fn schedule(&mut self) -> bool {
        if self.stage != TaskStage::New {
            return false;
        }
        self.stage = TaskStage::Queued;
        true
    }
    pub fn begin(&mut self) -> bool {
        if self.stage != TaskStage::Queued {
            return false;
        }
        self.stage = TaskStage::Running;
        true
    }
    pub fn set_priority(&mut self, priority: Priority) {
        if matches!(
            self.stage,
            TaskStage::New | TaskStage::Queued | TaskStage::Running
        ) {
            self.priority = priority;
        }
    }
    pub fn raise_priority(&mut self, priority: Priority) {
        self.set_priority(self.priority.min(priority));
    }
    pub fn lower_priority(&mut self, priority: Priority) {
        self.set_priority(self.priority.max(priority));
    }
    pub fn on_complete(
        &mut self,
        callback: impl FnOnce(&Result<T, ChunkTaskError>) + Send + 'static,
    ) {
        if let Some(result) = &self.result {
            callback(result);
        } else {
            self.callbacks.push(Box::new(callback));
        }
    }
    pub fn complete(&mut self, result: Result<T, ChunkTaskError>) -> bool {
        if self.result.is_some() {
            return false;
        }
        self.stage = if matches!(result, Err(ChunkTaskError::Cancelled)) {
            TaskStage::Cancelled
        } else {
            TaskStage::Complete
        };
        self.result = Some(result);
        if let Some(result) = &self.result {
            for callback in self.callbacks.drain(..) {
                callback(result);
            }
        }
        true
    }
    pub fn cancel(&mut self) -> bool {
        matches!(self.stage, TaskStage::New | TaskStage::Queued)
            && self.complete(Err(ChunkTaskError::Cancelled))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DataLoadStage {
    NotStarted,
    Loading,
    Processing,
    Completed,
    Cancelled,
}
#[derive(Debug)]
struct DataState {
    stage: DataLoadStage,
    priority: Priority,
    references: usize,
    dispatched: bool,
    read_claimed: bool,
}
pub struct GenericDataLoadTask<T> {
    state: Mutex<DataState>,
    result: Mutex<Option<Result<T, ChunkTaskError>>>,
}
impl<T> GenericDataLoadTask<T> {
    pub fn new(priority: Priority) -> Self {
        Self {
            state: Mutex::new(DataState {
                stage: DataLoadStage::NotStarted,
                priority,
                references: 0,
                dispatched: false,
                read_claimed: false,
            }),
            result: Mutex::new(None),
        }
    }
    pub fn stage(&self) -> DataLoadStage {
        lock(&self.state).stage
    }
    pub fn priority(&self) -> Priority {
        lock(&self.state).priority
    }
    pub fn set_priority(&self, priority: Priority) {
        let mut state = lock(&self.state);
        if !matches!(
            state.stage,
            DataLoadStage::Cancelled | DataLoadStage::Completed
        ) {
            state.priority = priority;
        }
    }
    pub fn schedule(&self, delayed: bool) -> bool {
        let mut state = lock(&self.state);
        if matches!(
            state.stage,
            DataLoadStage::Cancelled | DataLoadStage::Completed
        ) {
            return false;
        }
        let first = state.references == 0;
        let Some(references) = state.references.checked_add(1) else {
            return false;
        };
        state.references = references;
        if first {
            state.stage = DataLoadStage::Loading;
            state.dispatched = !delayed;
        }
        first && delayed
    }
    pub fn schedule_now(&self) -> bool {
        let mut state = lock(&self.state);
        if state.stage != DataLoadStage::Loading || state.dispatched {
            return false;
        }
        state.dispatched = true;
        true
    }
    pub fn begin_processing(&self) -> bool {
        let mut state = lock(&self.state);
        if state.stage != DataLoadStage::Loading || !state.dispatched {
            return false;
        }
        state.stage = DataLoadStage::Processing;
        true
    }
    pub fn complete(&self, result: Result<T, ChunkTaskError>) -> bool {
        let mut state = lock(&self.state);
        if state.stage != DataLoadStage::Processing {
            return false;
        }
        *lock(&self.result) = Some(result);
        state.stage = DataLoadStage::Completed;
        true
    }
    pub fn cancel(&self) -> bool {
        let mut state = lock(&self.state);
        if matches!(
            state.stage,
            DataLoadStage::Completed | DataLoadStage::Cancelled
        ) {
            return false;
        }
        state.references = state.references.saturating_sub(1);
        if state.references != 0 {
            return false;
        }
        *lock(&self.result) = Some(Err(ChunkTaskError::Cancelled));
        state.stage = DataLoadStage::Cancelled;
        true
    }
    pub fn run<R, P>(
        &self,
        read: impl FnOnce() -> Result<R, ChunkTaskError>,
        off_region: impl FnOnce(Result<R, ChunkTaskError>) -> Result<P, ChunkTaskError>,
        on_region: impl FnOnce(Result<P, ChunkTaskError>) -> Result<T, ChunkTaskError>,
    ) -> bool {
        {
            let mut state = lock(&self.state);
            if state.stage != DataLoadStage::Loading || !state.dispatched || state.read_claimed {
                return false;
            }
            state.read_claimed = true;
        }
        let data = read();
        if !self.begin_processing() {
            return false;
        }
        let processed = off_region(data);
        if self.stage() != DataLoadStage::Processing {
            return false;
        }
        self.complete(on_region(processed))
    }
    pub fn take_result(&self) -> Option<Result<T, ChunkTaskError>> {
        lock(&self.result).take()
    }
}

pub trait ChunkBackend {
    type Chunk;
    fn load_chunk(
        &mut self,
        pos: ChunkPos,
        priority: Priority,
    ) -> Result<Option<Self::Chunk>, ChunkTaskError>;
    fn data_load_failure(&mut self, _pos: ChunkPos, _kind: LoadDataKind, _error: &ChunkTaskError) {}
    fn load_poi_data(&mut self, pos: ChunkPos, priority: Priority) -> Result<(), ChunkTaskError>;
    fn load_entity_data(&mut self, pos: ChunkPos, priority: Priority)
    -> Result<(), ChunkTaskError>;
    fn empty_chunk(&mut self, pos: ChunkPos) -> Self::Chunk;
    fn persisted_status(&self, chunk: &Self::Chunk) -> ChunkStatus;
    fn light_correct(&self, chunk: &Self::Chunk) -> bool;
    fn set_light_correct(&mut self, chunk: &mut Self::Chunk, correct: bool);
    fn set_persisted_status(&mut self, chunk: &mut Self::Chunk, status: ChunkStatus);
    fn upgrade(
        &mut self,
        chunk: &mut Self::Chunk,
        task: &ChunkUpgradeGenericStatusTask,
        neighbors: &[(ChunkPos, &Self::Chunk)],
    ) -> Result<(), ChunkTaskError>;
    fn light(
        &mut self,
        pos: ChunkPos,
        chunk: &mut Self::Chunk,
        reuse: bool,
    ) -> Result<(), ChunkTaskError>;
    fn check_light_edges(
        &mut self,
        pos: ChunkPos,
        chunk: &mut Self::Chunk,
    ) -> Result<(), ChunkTaskError>;
    fn promote_full(
        &mut self,
        pos: ChunkPos,
        chunk: &mut Self::Chunk,
    ) -> Result<(), ChunkTaskError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoadDataKind {
    Chunk,
    Entities,
    Poi,
}

pub struct ChunkLoadTask {
    pub pos: ChunkPos,
    pub priority: Priority,
}
impl ChunkLoadTask {
    pub fn run<B: ChunkBackend>(
        &self,
        backend: &mut B,
        generate: bool,
    ) -> Result<B::Chunk, ChunkTaskError> {
        // Both auxiliary loads complete before the chunk can advance beyond EMPTY.
        if let Err(error) = backend.load_entity_data(self.pos, self.priority) {
            backend.data_load_failure(self.pos, LoadDataKind::Entities, &error);
        }
        if let Err(error) = backend.load_poi_data(self.pos, self.priority) {
            backend.data_load_failure(self.pos, LoadDataKind::Poi, &error);
        }
        match backend.load_chunk(self.pos, self.priority) {
            Ok(Some(chunk)) => Ok(chunk),
            Ok(None) if generate => Ok(backend.empty_chunk(self.pos)),
            Ok(None) => Err(ChunkTaskError::MissingChunk),
            Err(error @ ChunkTaskError::Backend(_)) => {
                backend.data_load_failure(self.pos, LoadDataKind::Chunk, &error);
                if generate {
                    Ok(backend.empty_chunk(self.pos))
                } else {
                    Err(error)
                }
            }
            Err(error) => Err(error),
        }
    }
}
pub struct ChunkLightTask {
    pub pos: ChunkPos,
}
impl ChunkLightTask {
    pub fn run<B: ChunkBackend>(
        &self,
        backend: &mut B,
        chunk: &mut B::Chunk,
    ) -> Result<(), ChunkTaskError> {
        let reuse =
            backend.light_correct(chunk) && backend.persisted_status(chunk) >= ChunkStatus::Light;
        if !reuse {
            backend.set_light_correct(chunk, false);
        }
        backend.light(self.pos, chunk, reuse)?;
        if reuse {
            backend.check_light_edges(self.pos, chunk)?;
        } else {
            backend.set_light_correct(chunk, true);
        }
        if backend.persisted_status(chunk) == ChunkStatus::InitializeLight {
            backend.set_persisted_status(chunk, ChunkStatus::Light);
        }
        Ok(())
    }
}
pub struct ChunkFullTask {
    pub pos: ChunkPos,
}
impl ChunkFullTask {
    pub fn run<B: ChunkBackend>(
        &self,
        backend: &mut B,
        chunk: &mut B::Chunk,
    ) -> Result<(), ChunkTaskError> {
        backend.promote_full(self.pos, chunk)
    }
}
pub struct ChunkUpgradeGenericStatusTask {
    pub pos: ChunkPos,
    pub target: ChunkStatus,
    pub generating: bool,
    pub priority: Priority,
}
impl ChunkUpgradeGenericStatusTask {
    pub fn run<B: ChunkBackend>(
        &self,
        backend: &mut B,
        chunk: &mut B::Chunk,
        neighbors: &[(ChunkPos, &B::Chunk)],
    ) -> Result<(), ChunkTaskError> {
        if !self.generating
            && !matches!(
                self.target,
                ChunkStatus::StructureStarts | ChunkStatus::InitializeLight
            )
        {
            return Ok(());
        }
        backend.upgrade(chunk, self, neighbors)?;
        if self.generating && backend.persisted_status(chunk) < self.target {
            backend.set_persisted_status(chunk, self.target);
        }
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct ChunkStep {
    pub direct: Vec<ChunkStatus>,
    pub accumulated: Vec<ChunkStatus>,
    pub block_write_radius: Option<u32>,
}
impl ChunkSystemChunkStep for ChunkStep {
    fn required_status_at_radius(&self, radius: usize) -> Option<ChunkStatus> {
        if radius == 0 && self.accumulated.is_empty() {
            Some(ChunkStatus::Empty)
        } else {
            self.accumulated.get(radius).copied()
        }
    }
}

fn build_pyramid(generation: bool) -> Vec<ChunkStep> {
    use ChunkStatus::*;
    let mut steps = Vec::<ChunkStep>::new();
    for status in ChunkStatus::ALL {
        let parent = steps.last();
        let mut direct = if parent.is_some() {
            vec![ChunkStatus::ALL[status as usize - 1]]
        } else {
            Vec::new()
        };
        let (additional, block_write_radius): (&[(ChunkStatus, usize)], _) = if generation {
            match status {
                StructureReferences | Biomes => (&[(StructureStarts, 8)], None),
                Terrain => (&[(StructureStarts, 8), (Biomes, 1)], Some(0)),
                Features => (&[(StructureStarts, 8), (Terrain, 1)], Some(1)),
                Light => (&[(InitializeLight, 1)], None),
                Spawn => (&[(Biomes, 1)], None),
                _ => (&[], None),
            }
        } else {
            (&[], None)
        };
        for &(needed, radius) in additional {
            if direct.len() <= radius {
                direct.resize(radius + 1, needed);
            }
            for entry in &mut direct[..=radius] {
                *entry = (*entry).max(needed);
            }
        }
        let mut accumulated = direct.clone();
        if let Some(parent) = parent {
            let parent_status = ChunkStatus::ALL[status as usize - 1];
            let offset = direct
                .iter()
                .rposition(|&needed| needed >= parent_status)
                .unwrap_or(0);
            for (distance, &needed) in parent.accumulated.iter().enumerate() {
                if let Some(existing) = accumulated.get_mut(offset + distance) {
                    *existing = (*existing).max(needed);
                } else {
                    accumulated.push(needed);
                }
            }
        }
        steps.push(ChunkStep {
            direct,
            accumulated,
            block_write_radius,
        });
    }
    steps
}

fn access_radii(loading: &[ChunkStep], generation: &[ChunkStep]) -> [usize; 10] {
    let mut table = [0; 10];
    for (i, (load, generate)) in loading.iter().zip(generation).enumerate().skip(1) {
        table[i] = [load, generate]
            .iter()
            .flat_map(|step| step.accumulated.iter().copied().enumerate())
            .map(|(radius, status)| radius + table[status as usize])
            .max()
            .unwrap_or(0);
    }
    table
}

type FullCallback = Box<dyn FnOnce(Result<FullChunkStatus, ChunkTaskError>) + Send>;
struct FullRequest {
    target: FullChunkStatus,
    callback: FullCallback,
}

struct Loaded<C> {
    phase: ChunkStatus,
    chunk: C,
}
type RequestCallback = Box<dyn FnOnce(Result<ChunkStatus, ChunkTaskError>) + Send>;
struct LoadRequest {
    pos: ChunkPos,
    target: ChunkStatus,
    priority: Priority,
    generate: bool,
    callback: RequestCallback,
}
pub struct ChunkTaskScheduler<B: ChunkBackend> {
    backend: B,
    loaded: HashMap<ChunkPos, Loaded<B::Chunk>>,
    pending: VecDeque<LoadRequest>,
    generation: Vec<ChunkStep>,
    loading: Vec<ChunkStep>,
    shutdown: bool,
    access_radii: [usize; 10],
    full_statuses: HashMap<ChunkPos, FullChunkStatus>,
    full_waiters: HashMap<ChunkPos, Vec<FullRequest>>,
}
impl<B: ChunkBackend> ChunkTaskScheduler<B> {
    pub fn new(backend: B) -> Self {
        let generation = build_pyramid(true);
        let loading = build_pyramid(false);
        let access_radii = access_radii(&loading, &generation);
        Self {
            backend,
            loaded: HashMap::new(),
            pending: VecDeque::new(),
            generation,
            loading,
            access_radii,
            full_statuses: HashMap::new(),
            full_waiters: HashMap::new(),
            shutdown: false,
        }
    }
    pub fn step(&self, status: ChunkStatus, generating: bool) -> &ChunkStep {
        if generating {
            &self.generation[status as usize]
        } else {
            &self.loading[status as usize]
        }
    }
    pub fn get(&self, pos: ChunkPos, least: ChunkStatus) -> Option<&B::Chunk> {
        self.loaded
            .get(&pos)
            .filter(|loaded| loaded.phase >= least)
            .map(|loaded| &loaded.chunk)
    }
    pub fn access_radius(&self, status: ChunkStatus) -> usize {
        self.access_radii[status as usize]
    }
    pub fn full_access_radius(&self, status: FullChunkStatus) -> Option<usize> {
        let radius = (status as usize).checked_sub(1)?;
        Some(radius + self.access_radius(ChunkStatus::Full))
    }
    pub fn full_status(&self, pos: ChunkPos) -> FullChunkStatus {
        self.full_statuses.get(&pos).copied().unwrap_or_default()
    }
    /// Called by the host's ticket manager when the holder reaches a new full status.
    pub fn set_full_status(&mut self, pos: ChunkPos, status: FullChunkStatus) {
        self.full_statuses.insert(pos, status);
        if let Some(waiters) = self.full_waiters.remove(&pos) {
            let mut pending = Vec::new();
            for waiter in waiters {
                if waiter.target <= status {
                    (waiter.callback)(Ok(status));
                } else {
                    pending.push(waiter);
                }
            }
            if !pending.is_empty() {
                self.full_waiters.insert(pos, pending);
            }
        }
    }
    pub fn schedule_ticking_state(
        &mut self,
        pos: ChunkPos,
        status: FullChunkStatus,
        ticket_level_allows_status: bool,
        priority: Priority,
        done: impl FnOnce(Result<FullChunkStatus, ChunkTaskError>) + Send + 'static,
    ) {
        if self.shutdown {
            return done(Err(ChunkTaskError::Shutdown));
        }
        if status == FullChunkStatus::Inaccessible {
            return done(Err(ChunkTaskError::InaccessibleStatus));
        }
        if !ticket_level_allows_status {
            return done(Err(ChunkTaskError::MissingTicket));
        }
        let current = self.full_status(pos);
        if current >= status {
            return done(Ok(current));
        }
        let radius = status as i32 - 1;
        for request in self.pending.iter_mut().filter(|request| {
            request
                .pos
                .x
                .wrapping_sub(pos.x)
                .unsigned_abs()
                .max(request.pos.z.wrapping_sub(pos.z).unsigned_abs())
                <= radius as u32
        }) {
            request.priority = request.priority.min(priority);
        }
        self.full_waiters.entry(pos).or_default().push(FullRequest {
            target: status,
            callback: Box::new(done),
        });
    }
    pub fn unload(&mut self, pos: ChunkPos) -> Option<B::Chunk> {
        self.full_statuses.remove(&pos);
        if let Some(waiters) = self.full_waiters.remove(&pos) {
            for waiter in waiters {
                (waiter.callback)(Err(ChunkTaskError::MissingChunk));
            }
        }
        self.loaded.remove(&pos).map(|loaded| loaded.chunk)
    }
    pub fn backend(&self) -> &B {
        &self.backend
    }
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }
    pub fn schedule(
        &mut self,
        pos: ChunkPos,
        target: ChunkStatus,
        generate: bool,
        priority: Priority,
        callback: impl FnOnce(Result<ChunkStatus, ChunkTaskError>) + Send + 'static,
    ) {
        if self.shutdown {
            callback(Err(ChunkTaskError::Shutdown));
        } else if let Some(loaded) = self
            .loaded
            .get(&pos)
            .filter(|loaded| loaded.phase >= target)
        {
            callback(Ok(loaded.phase));
        } else {
            self.pending.push_back(LoadRequest {
                pos,
                target,
                priority,
                generate,
                callback: Box::new(callback),
            });
        }
    }
    pub fn set_priority(&mut self, pos: ChunkPos, priority: Priority) {
        for request in self.pending.iter_mut().filter(|request| request.pos == pos) {
            request.priority = priority;
        }
    }
    pub fn execute_next(&mut self) -> bool {
        let Some(priority) = self.pending.iter().map(|request| request.priority).min() else {
            return false;
        };
        let Some(index) = self
            .pending
            .iter()
            .position(|request| request.priority == priority)
        else {
            return false;
        };
        let Some(request) = self.pending.remove(index) else {
            return false;
        };
        let result = self.advance(
            request.pos,
            request.target,
            request.generate,
            request.priority,
        );
        (request.callback)(result);
        true
    }
    pub fn halt(&mut self) {
        self.shutdown = true;
        for request in self.pending.drain(..) {
            (request.callback)(Err(ChunkTaskError::Shutdown));
        }
        for waiters in self.full_waiters.drain().map(|(_, waiters)| waiters) {
            for waiter in waiters {
                (waiter.callback)(Err(ChunkTaskError::Shutdown));
            }
        }
    }
    pub fn sync_load_non_full(
        &mut self,
        pos: ChunkPos,
        status: ChunkStatus,
    ) -> Result<&B::Chunk, ChunkTaskError> {
        if status == ChunkStatus::Full {
            return Err(ChunkTaskError::GenerationDisabled);
        }
        self.advance(pos, status, true, Priority::Blocking)?;
        self.get(pos, status).ok_or(ChunkTaskError::MissingChunk)
    }
    pub fn advance(
        &mut self,
        pos: ChunkPos,
        target: ChunkStatus,
        generate: bool,
        priority: Priority,
    ) -> Result<ChunkStatus, ChunkTaskError> {
        if self.shutdown {
            return Err(ChunkTaskError::Shutdown);
        }
        if !self.loaded.contains_key(&pos) {
            let chunk = ChunkLoadTask { pos, priority }.run(&mut self.backend, generate)?;
            self.loaded.insert(
                pos,
                Loaded {
                    chunk,
                    phase: ChunkStatus::Empty,
                },
            );
        }
        loop {
            let loaded = self.loaded.get(&pos).ok_or(ChunkTaskError::MissingChunk)?;
            let phase = loaded.phase;
            if phase >= target {
                return Ok(phase);
            }
            let next = phase.next().ok_or(ChunkTaskError::MissingChunk)?;
            let generating = self.backend.persisted_status(&loaded.chunk) < next;
            if generating && !generate {
                return Err(ChunkTaskError::GenerationDisabled);
            }
            let step = self.step(next, generating).clone();
            let radius = step.accumulated.len().saturating_sub(1);
            let order = ParallelSearchRadiusIteration::search(radius as i32).unwrap_or_default();
            for offset in order
                .iter()
                .filter(|offset| **offset != ChunkPos::default())
            {
                let distance = offset.x.unsigned_abs().max(offset.z.unsigned_abs()) as usize;
                if let Some(required) = step.required_status_at_radius(distance) {
                    self.advance(
                        ChunkPos::new(pos.x.wrapping_add(offset.x), pos.z.wrapping_add(offset.z)),
                        required,
                        generate,
                        priority,
                    )?;
                }
            }
            let mut loaded = self
                .loaded
                .remove(&pos)
                .ok_or(ChunkTaskError::MissingChunk)?;
            let result = match next {
                ChunkStatus::Full => {
                    ChunkFullTask { pos }.run(&mut self.backend, &mut loaded.chunk)
                }
                ChunkStatus::Light => {
                    ChunkLightTask { pos }.run(&mut self.backend, &mut loaded.chunk)
                }
                _ => {
                    let neighbors = order
                        .iter()
                        .filter_map(|offset| {
                            let neighbor = ChunkPos::new(
                                pos.x.wrapping_add(offset.x),
                                pos.z.wrapping_add(offset.z),
                            );
                            self.loaded
                                .get(&neighbor)
                                .map(|loaded| (neighbor, &loaded.chunk))
                        })
                        .collect::<Vec<_>>();
                    ChunkUpgradeGenericStatusTask {
                        pos,
                        target: next,
                        generating,
                        priority,
                    }
                    .run(&mut self.backend, &mut loaded.chunk, &neighbors)
                }
            };
            if result.is_ok() {
                loaded.phase = next;
            }
            self.loaded.insert(pos, loaded);
            result?;
        }
    }
}

pub struct MoonriseChunkLoadCounter {
    total: usize,
    ready: AtomicUsize,
}
impl MoonriseChunkLoadCounter {
    pub fn for_radius(radius: i32) -> Option<Self> {
        let width = usize::try_from(radius)
            .ok()?
            .checked_mul(2)?
            .checked_add(1)?;
        Some(Self {
            total: width.checked_mul(width)?,
            ready: AtomicUsize::new(0),
        })
    }
    pub fn loaded(&self) {
        let _ = self
            .ready
            .try_update(Ordering::AcqRel, Ordering::Acquire, |ready| {
                (ready < self.total).then(|| ready + 1)
            });
    }
    pub fn track_load_with_radius<B: ChunkBackend>(
        scheduler: &mut ChunkTaskScheduler<B>,
        center: ChunkPos,
        radius: i32,
        status: ChunkStatus,
        priority: Priority,
        done: impl FnOnce(Result<(), ChunkTaskError>) + Send + 'static,
    ) -> Result<Arc<Self>, ChunkTaskError> {
        let max = ParallelSearchRadiusIteration::MAX_RADIUS;
        if !(0..=max).contains(&radius) {
            return Err(ChunkTaskError::InvalidRadius);
        }
        let counter = Arc::new(Self::for_radius(radius).ok_or(ChunkTaskError::InvalidRadius)?);
        let completion = Arc::new(Mutex::new((counter.total_chunks(), Ok(()), Some(done))));
        for x in -radius..=radius {
            for z in -radius..=radius {
                let counter = Arc::clone(&counter);
                let completion = Arc::clone(&completion);
                let pos = ChunkPos::new(center.x.wrapping_add(x), center.z.wrapping_add(z));
                scheduler.schedule(pos, status, true, priority, move |result| {
                    let completed = {
                        let mut state = lock(&completion);
                        if state.1.is_ok() {
                            state.1 = result.clone().map(|_| ());
                        }
                        if result.is_ok() {
                            counter.loaded();
                        }
                        state.0 -= 1;
                        if state.0 == 0 {
                            state.2.take().map(|done| (done, state.1.clone()))
                        } else {
                            None
                        }
                    };
                    if let Some((done, result)) = completed {
                        done(result);
                    }
                });
            }
        }
        Ok(counter)
    }
    pub fn total_chunks(&self) -> usize {
        self.total
    }
    pub fn ready_chunks(&self) -> usize {
        self.ready.load(Ordering::Acquire)
    }
    pub fn pending_chunks(&self) -> usize {
        self.total.saturating_sub(self.ready_chunks())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progression_completes_once_and_replays_result() {
        let mut task =
            ChunkProgressionTask::<()>::new(ChunkPos::default(), ChunkStatus::Full, Priority::Low);
        assert!(task.schedule());
        assert!(task.begin());
        assert!(!task.cancel());
        assert!(task.complete(Ok(())));
        assert!(!task.complete(Err(ChunkTaskError::Cancelled)));
        task.on_complete(|result| assert_eq!(result, &Ok(())));
    }
    #[test]
    fn reference_counted_load_cancels_after_last_waiter() {
        let task = GenericDataLoadTask::<()>::new(Priority::Normal);
        assert!(task.schedule(true));
        assert!(!task.schedule(false));
        assert!(!task.cancel());
        assert!(task.schedule_now());
        assert!(task.begin_processing());
        assert!(task.cancel());
        assert!(!task.complete(Ok(())));
        assert_eq!(task.take_result(), Some(Err(ChunkTaskError::Cancelled)));
    }
    #[test]
    fn canvas_pyramid_has_different_light_requirements_for_load_and_generation() {
        let generation = build_pyramid(true);
        assert_eq!(generation[ChunkStatus::Full as usize].accumulated.len(), 12);
        assert_eq!(
            generation[ChunkStatus::Light as usize].required_status_at_radius(1),
            Some(ChunkStatus::InitializeLight)
        );
        assert_eq!(
            build_pyramid(false)[ChunkStatus::Light as usize].required_status_at_radius(1),
            None
        );
        let count = MoonriseChunkLoadCounter::for_radius(2).unwrap();
        count.loaded();
        assert_eq!((count.total_chunks(), count.pending_chunks()), (25, 24));
    }
}

#[cfg(test)]
mod scheduler_tests {
    use super::*;

    #[derive(Debug)]
    struct TestChunk {
        phase: ChunkStatus,
        lit: bool,
    }
    #[derive(Default)]
    struct TestWorld {
        full_on_disk: bool,
        load_edges: usize,
        targets: Vec<(ChunkPos, ChunkStatus)>,
    }
    impl ChunkBackend for TestWorld {
        type Chunk = TestChunk;
        fn load_chunk(
            &mut self,
            _: ChunkPos,
            _: Priority,
        ) -> Result<Option<TestChunk>, ChunkTaskError> {
            Ok(self.full_on_disk.then_some(TestChunk {
                phase: ChunkStatus::Full,
                lit: true,
            }))
        }
        fn empty_chunk(&mut self, _: ChunkPos) -> TestChunk {
            TestChunk {
                phase: ChunkStatus::Empty,
                lit: false,
            }
        }
        fn load_poi_data(&mut self, _: ChunkPos, _: Priority) -> Result<(), ChunkTaskError> {
            Ok(())
        }
        fn load_entity_data(&mut self, _: ChunkPos, _: Priority) -> Result<(), ChunkTaskError> {
            Ok(())
        }
        fn persisted_status(&self, chunk: &TestChunk) -> ChunkStatus {
            chunk.phase
        }
        fn light_correct(&self, chunk: &TestChunk) -> bool {
            chunk.lit
        }
        fn set_light_correct(&mut self, chunk: &mut TestChunk, correct: bool) {
            chunk.lit = correct;
        }
        fn set_persisted_status(&mut self, chunk: &mut TestChunk, phase: ChunkStatus) {
            chunk.phase = phase;
        }
        fn upgrade(
            &mut self,
            _: &mut TestChunk,
            task: &ChunkUpgradeGenericStatusTask,
            neighbors: &[(ChunkPos, &TestChunk)],
        ) -> Result<(), ChunkTaskError> {
            if task.generating && task.target == ChunkStatus::Terrain {
                let adjacent = ChunkPos::new(task.pos.x - 1, task.pos.z);
                assert!(
                    neighbors
                        .iter()
                        .any(|(pos, chunk)| *pos == adjacent && chunk.phase >= ChunkStatus::Biomes)
                );
            }
            self.targets.push((task.pos, task.target));
            Ok(())
        }
        fn light(
            &mut self,
            _: ChunkPos,
            _: &mut TestChunk,
            reuse: bool,
        ) -> Result<(), ChunkTaskError> {
            assert_eq!(reuse, self.full_on_disk);
            Ok(())
        }
        fn check_light_edges(
            &mut self,
            _: ChunkPos,
            _: &mut TestChunk,
        ) -> Result<(), ChunkTaskError> {
            self.load_edges += 1;
            Ok(())
        }
        fn promote_full(
            &mut self,
            _: ChunkPos,
            chunk: &mut TestChunk,
        ) -> Result<(), ChunkTaskError> {
            assert!(chunk.lit);
            chunk.phase = ChunkStatus::Full;
            Ok(())
        }
    }

    #[test]
    fn generation_advances_dependencies_before_full_promotion() {
        let mut scheduler = ChunkTaskScheduler::new(TestWorld::default());
        let pos = ChunkPos::default();
        assert_eq!(
            scheduler.advance(pos, ChunkStatus::Empty, false, Priority::Normal),
            Err(ChunkTaskError::MissingChunk)
        );
        assert_eq!(
            scheduler.advance(pos, ChunkStatus::Full, true, Priority::Normal),
            Ok(ChunkStatus::Full)
        );
        assert!(scheduler.get(pos, ChunkStatus::Full).unwrap().lit);
        assert!(
            scheduler
                .get(ChunkPos::new(-1, 0), ChunkStatus::InitializeLight)
                .is_some()
        );
        assert_eq!(scheduler.backend().load_edges, 0);
    }

    #[test]
    fn loaded_chunks_use_load_pyramid_and_check_light_edges() {
        let world = TestWorld {
            full_on_disk: true,
            ..TestWorld::default()
        };
        let mut scheduler = ChunkTaskScheduler::new(world);
        let pos = ChunkPos::default();
        assert_eq!(
            scheduler.advance(pos, ChunkStatus::Full, false, Priority::Normal),
            Ok(ChunkStatus::Full)
        );
        assert_eq!(
            scheduler.backend().targets,
            [
                (pos, ChunkStatus::StructureStarts),
                (pos, ChunkStatus::InitializeLight)
            ]
        );
        assert_eq!(scheduler.backend().load_edges, 1);
        assert!(
            scheduler
                .get(ChunkPos::new(-1, 0), ChunkStatus::Empty)
                .is_none()
        );
    }

    #[test]
    fn entity_ticking_waiters_only_complete_after_status_transition() {
        let mut scheduler = ChunkTaskScheduler::new(TestWorld::default());
        let pos = ChunkPos::default();
        let (tx, rx) = std::sync::mpsc::channel();
        scheduler.schedule_ticking_state(
            pos,
            FullChunkStatus::EntityTicking,
            true,
            Priority::Normal,
            move |result| tx.send(result).unwrap(),
        );
        scheduler.set_full_status(pos, FullChunkStatus::BlockTicking);
        assert!(rx.try_recv().is_err());
        scheduler.set_full_status(pos, FullChunkStatus::EntityTicking);
        assert_eq!(rx.try_recv().unwrap(), Ok(FullChunkStatus::EntityTicking));
        assert_eq!(
            scheduler.full_access_radius(FullChunkStatus::EntityTicking),
            Some(scheduler.access_radius(ChunkStatus::Full) + 2)
        );
    }

    #[test]
    fn radius_load_completes_all_positions_and_counts_each() {
        let mut scheduler = ChunkTaskScheduler::new(TestWorld::default());
        let (tx, rx) = std::sync::mpsc::channel();
        let counter = MoonriseChunkLoadCounter::track_load_with_radius(
            &mut scheduler,
            ChunkPos::default(),
            1,
            ChunkStatus::Empty,
            Priority::Normal,
            move |result| tx.send(result).unwrap(),
        )
        .unwrap();
        assert_eq!(counter.pending_chunks(), 9);
        for _ in 0..9 {
            assert!(scheduler.execute_next());
        }
        assert!(!scheduler.execute_next());
        assert_eq!(rx.try_recv().unwrap(), Ok(()));
        assert_eq!(counter.ready_chunks(), 9);
    }
}

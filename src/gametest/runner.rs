use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::Arc,
    time::Instant,
};

use crate::phys::Vec3;

use super::{
    EnvironmentActivation, EnvironmentHolder, EnvironmentRegistry, GameTestException,
    GameTestHelper, GameTestInstance, GameTestSequence, GameTestWorld, GlobalPos,
    ReportGameListener, RetryOptions, Rotation, StructureGridSpawner, StructureUtils, TestAction,
    TestFunctionRegistry, TestId, TestReporter, TestStatus, TestStructure, data::invalid,
    messages::translated,
};

#[derive(Clone, Debug)]
pub struct TestAttempt {
    pub id: TestId,
    pub test: Arc<GameTestInstance>,
    pub position: Option<GlobalPos>,
    pub rotation: Rotation,
    pub tick: i32,
    pub started: bool,
    pub done: bool,
    pub run_time_ms: u64,
    pub error: Option<GameTestException>,
}

impl TestAttempt {
    pub fn is_required(&self) -> bool {
        self.test.data().required
    }
    pub fn has_succeeded(&self) -> bool {
        self.done && self.error.is_none()
    }
    pub fn has_failed(&self) -> bool {
        self.error.is_some()
    }
}

pub trait GameTestListener {
    fn test_structure_loaded(&mut self, _test: &TestAttempt) {}
    fn test_passed(&mut self, _test: &TestAttempt) {}
    fn test_failed(&mut self, _test: &TestAttempt) {}
    fn test_added_for_rerun(&mut self, _original: &TestAttempt, _copy: &TestAttempt) {}
}

pub struct GameTestInfo {
    pub id: TestId,
    pub test: Arc<GameTestInstance>,
    pub position: Option<GlobalPos>,
    pub extra_rotation: Rotation,
    pub retry_options: RetryOptions,
    pub(crate) final_check_added: bool,
    structure: Option<TestStructure>,
    placed: bool,
    chunks_loaded: bool,
    tick: i32,
    started: Option<Instant>,
    elapsed: Option<u64>,
    done: bool,
    error: Option<GameTestException>,
    scheduled: Vec<(i64, TestAction)>,
    sequences: Vec<GameTestSequence>,
    report: ReportGameListener,
    tracker_index: usize,
}

impl GameTestInfo {
    pub fn new(
        id: TestId,
        test: Arc<GameTestInstance>,
        extra_rotation: Rotation,
        retry_options: RetryOptions,
    ) -> Self {
        Self {
            id,
            test,
            extra_rotation,
            retry_options,
            position: None,
            final_check_added: false,
            structure: None,
            placed: false,
            chunks_loaded: false,
            tick: 0,
            started: None,
            elapsed: None,
            done: false,
            error: None,
            scheduled: Vec::new(),
            sequences: Vec::new(),
            report: ReportGameListener::default(),
            tracker_index: 0,
        }
    }

    pub fn start_execution(&mut self, delay: i32) {
        self.tick = self
            .test
            .data()
            .setup_ticks
            .wrapping_add(delay)
            .wrapping_add(1)
            .wrapping_neg();
    }

    pub fn copy_reset(&self) -> Self {
        let mut copy = Self::new(
            self.id.clone(),
            self.test.clone(),
            self.extra_rotation,
            self.retry_options,
        );
        copy.position = self.position.clone();
        copy.report = self.report;
        copy
    }

    pub fn dimension(&self) -> &TestId {
        self.position
            .as_ref()
            .map_or(&self.test.data().dimension, |pos| &pos.dimension)
    }
    pub fn max_ticks(&self) -> i32 {
        self.test.data().max_ticks
    }
    pub fn tick_count(&self) -> i32 {
        self.tick
    }
    pub fn rotation(&self) -> Rotation {
        self.test.data().rotation.compose(self.extra_rotation)
    }
    pub fn structure(&self) -> Option<&TestStructure> {
        self.structure.as_ref()
    }
    pub fn has_started(&self) -> bool {
        self.started.is_some()
    }
    pub fn is_done(&self) -> bool {
        self.done
    }
    pub fn error(&self) -> Option<&GameTestException> {
        self.error.as_ref()
    }
    pub fn run_time_ms(&self) -> u64 {
        self.elapsed
            .or_else(|| {
                self.started
                    .map(|started| started.elapsed().as_millis() as u64)
            })
            .unwrap_or(0)
    }

    pub fn snapshot(&self) -> TestAttempt {
        TestAttempt {
            id: self.id.clone(),
            test: self.test.clone(),
            position: self.position.clone(),
            rotation: self.rotation(),
            tick: self.tick,
            started: self.has_started(),
            done: self.done,
            run_time_ms: self.run_time_ms(),
            error: self.error.clone(),
        }
    }

    pub fn prepare_test_structure(&mut self, world: &mut dyn GameTestWorld) -> io::Result<bool> {
        let anchor = self
            .position
            .clone()
            .ok_or_else(|| invalid("This GameTestInfo has no position"))?;
        let data = self.test.data();
        let structure = TestStructure {
            size: world
                .structure_size(&anchor.dimension, &data.structure)
                .unwrap_or([1, 1, 1]),
            anchor,
            test: self.id.clone(),
            rotation: self.rotation(),
            extra_rotation: self.extra_rotation,
            padding: data.padding,
            sky_access: data.sky_access,
        };
        world.install_test_structure(&structure)?;
        self.structure = world.test_structure(&structure.anchor);
        if self.structure.is_none() {
            return Ok(false);
        }
        self.place_structure(world);
        Ok(true)
    }

    pub fn place_structure(&mut self, world: &mut dyn GameTestWorld) {
        if self.placed {
            return;
        }
        let Some(structure) = &self.structure else {
            return;
        };
        let placed = world.place_template(structure, &self.test.data().structure);
        world.encase_structure(structure);
        world.clear_ticks_and_events(&structure.anchor.dimension, structure.test_bounds());
        if !placed {
            self.fail(GameTestException::assertion(
                translated(
                    "test.error.structure.failure",
                    vec![self.id.to_string().into()],
                ),
                self.tick,
            ));
        }
        self.placed = true;
        self.report.test_structure_loaded();
    }

    pub fn schedule(&mut self, tick: i64, action: TestAction) {
        self.scheduled.push((tick, action));
    }

    pub fn create_sequence(&mut self) -> &mut GameTestSequence {
        self.sequences.push(GameTestSequence::new(self.tick));
        self.sequences.last_mut().unwrap()
    }

    pub fn fail(&mut self, error: GameTestException) {
        self.error = Some(error);
    }
    fn finish(&mut self) {
        if !self.done {
            self.elapsed = Some(self.run_time_ms());
            self.done = true;
        }
    }

    pub fn succeed(&mut self, world: &mut dyn GameTestWorld) {
        if self.error.is_none() {
            self.finish();
            if let Some(structure) = &self.structure {
                world.discard_non_players(
                    self.dimension(),
                    structure.bounds().inflate(Vec3::splat(1.0)),
                );
            }
        }
    }

    pub fn tick(&mut self, world: &mut dyn GameTestWorld, functions: &TestFunctionRegistry) {
        if self.done {
            return;
        }
        if !self.placed {
            self.fail(GameTestException::assertion(
                translated("test.error.ticking_without_structure", vec![]),
                self.tick,
            ));
        }
        if self.structure.is_none() {
            self.fail(GameTestException::assertion(
                translated("test.error.missing_block_entity", vec![]),
                self.tick,
            ));
        }
        if self.error.is_some() {
            self.finish();
        } else if !self.chunks_loaded {
            if !world.chunks_ticking(self.dimension(), self.structure.as_ref().unwrap().bounds()) {
                return;
            }
            self.chunks_loaded = true;
        }
        self.tick = self.tick.wrapping_add(1);
        if self.tick < 0 {
            return;
        }

        if !self.has_started() {
            self.started = Some(Instant::now());
            let Some(position) = &self.position else {
                return;
            };
            world.set_test_status(position, TestStatus::Running);
            let test = self.test.clone();
            if let Err(error) =
                run_test_action(|| test.run(&mut GameTestHelper { info: self, world }, functions))
            {
                self.fail(error);
            }
        }

        let (due, pending): (Vec<_>, Vec<_>) = std::mem::take(&mut self.scheduled)
            .into_iter()
            .partition(|(time, _)| *time <= i64::from(self.tick));
        self.scheduled = pending;
        for (_, mut action) in due {
            if let Err(error) =
                run_test_action(|| action(&mut GameTestHelper { info: self, world }))
            {
                self.fail(error);
            }
        }

        let timed_out = self.tick > self.max_ticks();
        let mut sequences = std::mem::take(&mut self.sequences);
        if timed_out && sequences.is_empty() {
            self.timeout("test.error.timeout.no_result");
        } else {
            for sequence in &mut sequences {
                let mut helper = GameTestHelper { info: self, world };
                if timed_out {
                    sequence.tick_and_fail_if_not_complete(&mut helper);
                } else {
                    sequence.tick_and_continue(&mut helper);
                }
            }
            if timed_out && self.error.is_none() {
                self.timeout("test.error.timeout.no_sequences_finished");
            }
        }
        sequences.append(&mut self.sequences);
        self.sequences = sequences;
    }

    fn timeout(&mut self, key: &str) {
        self.fail(GameTestException::timeout(translated(
            key,
            vec![i64::from(self.max_ticks()).into()],
        )));
    }
}

fn run_test_action(action: impl FnOnce() -> super::TestResult) -> super::TestResult {
    match catch_unwind(AssertUnwindSafe(action)) {
        Ok(result) => result,
        Err(panic) => {
            let description = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| panic.downcast_ref::<&str>().copied())
                .unwrap_or("Test callback panicked");
            Err(GameTestException::unknown(description))
        }
    }
}

pub struct GameTestBatch {
    pub index: usize,
    pub tests: Vec<GameTestInfo>,
    pub environment: EnvironmentHolder,
    pub dimension: TestId,
}
impl GameTestBatch {
    pub fn new(
        index: usize,
        tests: Vec<GameTestInfo>,
        environment: EnvironmentHolder,
        dimension: TestId,
    ) -> io::Result<Self> {
        if tests.is_empty() {
            return Err(invalid(
                "A GameTestBatch must include at least one GameTestInfo!",
            ));
        }
        Ok(Self {
            index,
            tests,
            environment,
            dimension,
        })
    }
}

pub struct GameTestBatchFactory;
impl GameTestBatchFactory {
    pub const MAX_TESTS_PER_BATCH: usize = 50;

    pub fn direct(id: TestId, test: Arc<GameTestInstance>) -> GameTestInfo {
        GameTestInfo::new(id, test, Rotation::None, RetryOptions::NO_RETRIES)
    }

    pub fn divide_into_batches(
        tests: impl IntoIterator<Item = (TestId, Arc<GameTestInstance>)>,
        world: &dyn GameTestWorld,
        mut decorate: impl FnMut(TestId, Arc<GameTestInstance>) -> Vec<GameTestInfo>,
    ) -> io::Result<Vec<GameTestBatch>> {
        let dimensions = world.dimensions();
        let mut decorated = Vec::new();
        for (id, test) in tests {
            let dim = &test.data().dimension;
            if !dimensions.contains(dim) {
                return Err(invalid(format!("Missing level for dimension: {dim}")));
            }
            decorated.extend(decorate(id, test));
        }
        Self::from_game_test_info(decorated, Self::MAX_TESTS_PER_BATCH)
    }

    pub fn from_game_test_info(
        tests: Vec<GameTestInfo>,
        max: usize,
    ) -> io::Result<Vec<GameTestBatch>> {
        if max == 0 {
            return Err(invalid("Batch size must be positive"));
        }
        let mut groups: Vec<(EnvironmentHolder, TestId, Vec<GameTestInfo>)> = Vec::new();
        for test in tests {
            let data = test.test.data();
            if let Some((_, _, tests)) = groups.iter_mut().find(|(environment, dimension, _)| {
                same_environment(environment, &data.environment) && dimension == &data.dimension
            }) {
                tests.push(test);
            } else {
                groups.push((data.environment.clone(), data.dimension.clone(), vec![test]));
            }
        }

        let mut batches = Vec::new();
        for (environment, dimension, tests) in groups {
            let mut tests = tests.into_iter();
            for index in 0.. {
                let group: Vec<_> = tests.by_ref().take(max).collect();
                if group.is_empty() {
                    break;
                }
                batches.push(GameTestBatch::new(
                    index,
                    group,
                    environment.clone(),
                    dimension.clone(),
                )?);
            }
        }
        Ok(batches)
    }
}

// Registries intern reference holders. Separately created direct holders have identity.
fn same_environment(a: &EnvironmentHolder, b: &EnvironmentHolder) -> bool {
    match (a, b) {
        (EnvironmentHolder::Reference(a), EnvironmentHolder::Reference(b)) => a == b,
        (EnvironmentHolder::Direct(a), EnvironmentHolder::Direct(b)) => Arc::ptr_eq(a, b),
        _ => false,
    }
}

fn release_batch_chunks(world: &mut dyn GameTestWorld, batch: &GameTestBatch) {
    let mut dimensions = BTreeSet::from([&batch.dimension]);
    dimensions.extend(batch.tests.iter().map(GameTestInfo::dimension));
    for dimension in dimensions {
        world.unforce_chunks(dimension);
    }
}

pub trait GameTestBatchListener {
    fn test_batch_starting(&mut self, _batch: &GameTestBatch) {}
    fn test_batch_finished(&mut self, _batch: &GameTestBatch) {}
}

#[derive(Default)]
pub struct MultipleTestTracker {
    tests: Vec<TestAttempt>,
    listeners: Vec<Box<dyn GameTestListener>>,
}
impl MultipleTestTracker {
    pub fn new(tests: Vec<TestAttempt>) -> Self {
        Self {
            tests,
            listeners: Vec::new(),
        }
    }
    pub fn add_listener(&mut self, listener: impl GameTestListener + 'static) {
        self.listeners.push(Box::new(listener));
    }
    pub fn add_failure_listener(&mut self, callback: impl FnMut(&TestAttempt) + 'static) {
        struct FailureListener<F>(F);
        impl<F: FnMut(&TestAttempt)> GameTestListener for FailureListener<F> {
            fn test_failed(&mut self, test: &TestAttempt) {
                (self.0)(test);
            }
        }
        self.add_listener(FailureListener(callback));
    }
    pub fn add_test_to_track(&mut self, test: TestAttempt) -> usize {
        let index = self.tests.len();
        self.tests.push(test);
        index
    }
    pub fn update(&mut self, index: usize, test: TestAttempt) {
        if !self.tests[index].done && test.done {
            for listener in &mut self.listeners {
                if test.has_failed() {
                    listener.test_failed(&test);
                } else {
                    listener.test_passed(&test);
                }
            }
        }
        self.tests[index] = test;
    }
    fn structure_loaded(&mut self, test: &TestAttempt) {
        for listener in &mut self.listeners {
            listener.test_structure_loaded(test);
        }
    }
    fn add_test_for_rerun(&mut self, original: &TestAttempt, copy: TestAttempt) -> usize {
        for listener in &mut self.listeners {
            listener.test_added_for_rerun(original, &copy);
        }
        self.add_test_to_track(copy)
    }
    pub fn remove(&mut self, index: usize) -> TestAttempt {
        self.tests.remove(index)
    }
    pub fn tests(&self) -> &[TestAttempt] {
        &self.tests
    }
    pub fn total_count(&self) -> usize {
        self.tests.len()
    }
    pub fn done_count(&self) -> usize {
        self.tests.iter().filter(|test| test.done).count()
    }
    pub fn is_done(&self) -> bool {
        self.total_count() == self.done_count()
    }
    pub fn failed_required(&self) -> impl Iterator<Item = &TestAttempt> {
        self.tests
            .iter()
            .filter(|test| test.has_failed() && test.is_required())
    }
    pub fn failed_optional(&self) -> impl Iterator<Item = &TestAttempt> {
        self.tests
            .iter()
            .filter(|test| test.has_failed() && !test.is_required())
    }
    pub fn failed_required_count(&self) -> usize {
        self.failed_required().count()
    }
    pub fn failed_optional_count(&self) -> usize {
        self.failed_optional().count()
    }
    pub fn has_failed_required(&self) -> bool {
        self.failed_required().next().is_some()
    }
    pub fn has_failed_optional(&self) -> bool {
        self.failed_optional().next().is_some()
    }
    pub fn progress_bar(&self) -> String {
        let mut result = String::from("[");
        result.extend(self.tests.iter().map(|test| {
            if !test.started {
                ' '
            } else if test.has_succeeded() {
                '+'
            } else if test.has_failed() {
                if test.is_required() { 'X' } else { 'x' }
            } else {
                '_'
            }
        }));
        result.push(']');
        result
    }
}
impl std::fmt::Display for MultipleTestTracker {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.progress_bar())
    }
}

#[derive(Default)]
pub struct FailedTestTracker(BTreeMap<TestId, Arc<GameTestInstance>>);

impl FailedTestTracker {
    pub fn last_failed_tests(&self) -> impl Iterator<Item = (&TestId, &Arc<GameTestInstance>)> {
        self.0.iter()
    }
    pub fn remember_failed_test(&mut self, id: TestId, test: Arc<GameTestInstance>) {
        self.0.insert(id, test);
    }
    pub fn forget_failed_tests(&mut self) {
        self.0.clear();
    }
}

pub trait StructureSpawner {
    fn on_batch_start(&mut self, _world: &mut dyn GameTestWorld) {}
    fn spawn_structure(
        &mut self,
        info: &mut GameTestInfo,
        world: &mut dyn GameTestWorld,
    ) -> io::Result<bool>;
}

impl StructureSpawner for StructureGridSpawner {
    fn on_batch_start(&mut self, world: &mut dyn GameTestWorld) {
        StructureGridSpawner::on_batch_start(self, world);
    }
    fn spawn_structure(
        &mut self,
        info: &mut GameTestInfo,
        world: &mut dyn GameTestWorld,
    ) -> io::Result<bool> {
        let dim = info.dimension().clone();
        info.position = Some(GlobalPos {
            pos: self.next_corner(&dim),
            dimension: dim,
        });
        if !info.prepare_test_structure(world)? {
            return Ok(false);
        }
        info.start_execution(1);
        self.record_spawn(info.structure().unwrap().clone());
        Ok(true)
    }
}

#[derive(Default)]
pub struct GameTestTicker {
    state: TickerState,
}
#[derive(Default, PartialEq, Eq)]
enum TickerState {
    #[default]
    Idle,
    Running,
    Halting,
}

impl GameTestTicker {
    pub fn clear(&mut self, runner: &mut GameTestRunner, world: &mut dyn GameTestWorld) {
        if self.state == TickerState::Idle {
            runner.stop(world);
        } else {
            self.state = TickerState::Halting;
        }
    }

    pub fn tick(
        &mut self,
        runner: &mut GameTestRunner,
        world: &mut dyn GameTestWorld,
        functions: &TestFunctionRegistry,
        environments: &EnvironmentRegistry,
        reporter: &mut dyn TestReporter,
    ) -> io::Result<()> {
        self.state = TickerState::Running;
        let result = runner.tick(world, functions, environments, reporter);
        let halting = std::mem::take(&mut self.state) == TickerState::Halting;
        if halting || result.is_err() {
            self.clear(runner, world);
        }
        result
    }
}

pub struct GameTestRunner {
    pending: VecDeque<GameTestBatch>,
    current: Option<GameTestBatch>,
    active: Vec<Option<usize>>,
    reruns: Vec<GameTestInfo>,
    previous_structures: Vec<TestStructure>,
    environment: Option<EnvironmentActivation>,
    batch_listeners: Vec<Box<dyn GameTestBatchListener>>,
    listeners: Vec<Box<dyn GameTestListener>>,
    new_spawner: Option<Box<dyn StructureSpawner>>,
    existing_spawner: Option<Box<dyn StructureSpawner>>,
    use_grid_for_existing: bool,
    tests_per_batch: usize,
    halt_on_error: bool,
    clear_between_batches: bool,
    stopped: bool,
    pub tracker: MultipleTestTracker,
    pub failed_tests: FailedTestTracker,
    initial_count: usize,
}

impl GameTestRunner {
    pub const DEFAULT_TESTS_PER_ROW: i32 = 8;

    pub fn from_info(tests: Vec<GameTestInfo>) -> io::Result<Self> {
        Ok(Self::from_batches(
            GameTestBatchFactory::from_game_test_info(
                tests,
                GameTestBatchFactory::MAX_TESTS_PER_BATCH,
            )?,
        ))
    }

    pub fn from_batches(mut batches: Vec<GameTestBatch>) -> Self {
        let tests: Vec<_> = batches
            .iter_mut()
            .flat_map(|batch| &mut batch.tests)
            .enumerate()
            .map(|(index, test)| {
                test.tracker_index = index;
                test.snapshot()
            })
            .collect();
        let initial_count = tests.len();
        Self {
            pending: batches.into(),
            current: None,
            active: Vec::new(),
            reruns: Vec::new(),
            previous_structures: Vec::new(),
            environment: None,
            batch_listeners: Vec::new(),
            listeners: Vec::new(),
            new_spawner: None,
            existing_spawner: None,
            use_grid_for_existing: false,
            tests_per_batch: GameTestBatchFactory::MAX_TESTS_PER_BATCH,
            halt_on_error: false,
            clear_between_batches: false,
            stopped: true,
            tracker: MultipleTestTracker::new(tests),
            failed_tests: FailedTestTracker::default(),
            initial_count,
        }
    }

    pub fn with_grid(mut self, spawner: StructureGridSpawner, use_for_existing: bool) -> Self {
        self.new_spawner = Some(Box::new(spawner));
        self.use_grid_for_existing = use_for_existing;
        self
    }
    pub fn with_new_spawner(mut self, spawner: impl StructureSpawner + 'static) -> Self {
        self.new_spawner = Some(Box::new(spawner));
        self
    }
    pub fn with_existing_spawner(mut self, spawner: impl StructureSpawner + 'static) -> Self {
        self.existing_spawner = Some(Box::new(spawner));
        self
    }
    pub fn with_tests_per_batch(mut self, max: usize) -> Self {
        self.tests_per_batch = max;
        self
    }
    pub fn halt_on_error(mut self) -> Self {
        self.halt_on_error = true;
        self
    }
    pub fn clear_between_batches(mut self) -> Self {
        self.clear_between_batches = true;
        self
    }
    pub fn add_listener(&mut self, listener: impl GameTestListener + 'static) {
        self.listeners.push(Box::new(listener));
    }
    pub fn add_batch_listener(&mut self, listener: impl GameTestBatchListener + 'static) {
        self.batch_listeners.push(Box::new(listener));
    }
    pub fn initial_count(&self) -> usize {
        self.initial_count
    }
    pub fn is_stopped(&self) -> bool {
        self.stopped
    }

    pub fn start(
        &mut self,
        world: &mut dyn GameTestWorld,
        environments: &EnvironmentRegistry,
    ) -> io::Result<()> {
        self.stopped = false;
        let result = self.advance(world, environments);
        if result.is_err() {
            self.stop(world);
        }
        result
    }

    pub fn stop(&mut self, world: &mut dyn GameTestWorld) {
        self.stopped = true;
        self.end_environment(world);
        if let Some(batch) = self.current.take() {
            release_batch_chunks(world, &batch);
        }
        self.pending.clear();
        self.reruns.clear();
        self.active.clear();
    }

    fn end_environment(&mut self, world: &mut dyn GameTestWorld) {
        if let Some(environment) = self.environment.take() {
            environment.teardown(world);
        }
    }

    fn advance(
        &mut self,
        world: &mut dyn GameTestWorld,
        environments: &EnvironmentRegistry,
    ) -> io::Result<()> {
        loop {
            if self.pending.is_empty() {
                self.end_environment(world);
                if self.reruns.is_empty() {
                    self.stopped = true;
                    return Ok(());
                }
                let tests = std::mem::take(&mut self.reruns);
                self.pending =
                    GameTestBatchFactory::from_game_test_info(tests, self.tests_per_batch)?.into();
                self.previous_structures.clear();
            }
            self.current = self.pending.pop_front();
            if self.clear_between_batches {
                for structure in self.previous_structures.drain(..) {
                    StructureUtils::clear_space_for_structure(world, &structure);
                    world.destroy_test_structure(&structure.anchor);
                }
            }
            if let Some(spawner) = &mut self.existing_spawner {
                spawner.on_batch_start(world);
            }
            if let Some(spawner) = &mut self.new_spawner {
                spawner.on_batch_start(world);
            }
            self.active.clear();
            let batch = self.current.as_mut().unwrap();
            for info in &mut batch.tests {
                let index = info.tracker_index;
                let spawned = match info.position.is_some() {
                    true if self.existing_spawner.is_some() => self
                        .existing_spawner
                        .as_mut()
                        .unwrap()
                        .spawn_structure(info, world)?,
                    true if !self.use_grid_for_existing => {
                        let spawned = info.prepare_test_structure(world)?;
                        if spawned {
                            info.start_execution(1);
                        }
                        spawned
                    }
                    _ => match &mut self.new_spawner {
                        Some(spawner) => spawner.spawn_structure(info, world)?,
                        None => false,
                    },
                };
                let snapshot = info.snapshot();
                if spawned {
                    self.tracker.structure_loaded(&snapshot);
                    for listener in &mut self.listeners {
                        listener.test_structure_loaded(&snapshot);
                    }
                }
                self.tracker.update(index, snapshot);
                self.active.push(spawned.then_some(index));
            }
            self.end_environment(world);
            let batch = self.current.as_ref().unwrap();
            self.environment = Some(EnvironmentActivation::activate(
                &batch.environment,
                batch.dimension.clone(),
                environments,
                world,
            )?);
            let batch = self.current.as_ref().unwrap();
            for listener in &mut self.batch_listeners {
                listener.test_batch_starting(batch);
            }
            if self.active.iter().any(Option::is_some) {
                return Ok(());
            }
            self.finish_batch(world);
        }
    }

    fn finish_batch(&mut self, world: &mut dyn GameTestWorld) {
        if let Some(batch) = self.current.take() {
            for listener in &mut self.batch_listeners {
                listener.test_batch_finished(&batch);
            }
            release_batch_chunks(world, &batch);
            self.previous_structures = batch
                .tests
                .iter()
                .filter_map(|test| test.structure().cloned())
                .collect();
        }
    }

    fn tick(
        &mut self,
        world: &mut dyn GameTestWorld,
        functions: &TestFunctionRegistry,
        environments: &EnvironmentRegistry,
        reporter: &mut dyn TestReporter,
    ) -> io::Result<()> {
        let Some(batch) = self.current.as_mut() else {
            return Ok(());
        };
        let mut halt = false;
        for (info, index) in batch.tests.iter_mut().zip(&mut self.active) {
            let Some(tracker_index) = *index else {
                continue;
            };
            info.tick(world, functions);
            let snapshot = info.snapshot();
            if info.is_done() {
                *index = None;
                let rerun = info
                    .report
                    .complete(&snapshot, info.retry_options, world, reporter);
                if rerun {
                    let mut copy = info.copy_reset();
                    let copy_snapshot = copy.snapshot();
                    for listener in &mut self.listeners {
                        listener.test_added_for_rerun(&snapshot, &copy_snapshot);
                    }
                    copy.tracker_index = self.tracker.add_test_for_rerun(&snapshot, copy_snapshot);
                    self.reruns.push(copy);
                }
                if snapshot.has_failed() {
                    self.failed_tests
                        .remember_failed_test(snapshot.id.clone(), snapshot.test.clone());
                    for listener in &mut self.listeners {
                        listener.test_failed(&snapshot);
                    }
                    halt |= self.halt_on_error;
                } else {
                    if let Some(structure) = info.structure() {
                        world.remove_barriers(structure);
                    }
                    for listener in &mut self.listeners {
                        listener.test_passed(&snapshot);
                    }
                }
            }
            self.tracker.update(tracker_index, snapshot);
        }
        if halt {
            self.stop(world);
        } else if self.active.iter().all(Option::is_none) {
            self.finish_batch(world);
            self.advance(world, environments)?;
        }
        Ok(())
    }
}

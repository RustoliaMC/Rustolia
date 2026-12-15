use std::{
    any::Any,
    collections::{BTreeMap, HashMap},
    io,
    marker::PhantomData,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Condvar, Mutex, RwLock,
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use serde_json::Value;

use super::{
    CloseableResourceManager, MultiPackResourceManager, Resource, ResourceManager, ResourceMap,
    ResourceProvider, ResourceStacks, Selector,
};
use crate::packs::{PackHandle, PackType, ResourceId};

pub type Prepared = Box<dyn Any + Send>;
pub type ReloadTask = Box<dyn FnOnce() + Send>;
pub type ReloadExecutor = Arc<dyn Fn(ReloadTask) -> io::Result<()> + Send + Sync>;

pub fn thread_executor() -> ReloadExecutor {
    Arc::new(|task| thread::Builder::new().spawn(task).map(|_| ()))
}

pub fn inline_executor() -> ReloadExecutor {
    Arc::new(|task| {
        task();
        Ok(())
    })
}

#[derive(Clone)]
pub struct SharedState {
    manager: Arc<dyn ResourceManager>,
    values: Arc<RwLock<HashMap<usize, SharedValue>>>,
}

type SharedValue = (Arc<()>, Arc<dyn Any + Send + Sync>);

pub struct StateKey<T> {
    id: Arc<()>,
    value_type: PhantomData<fn() -> T>,
}

impl<T> Default for StateKey<T> {
    fn default() -> Self {
        Self {
            id: Arc::new(()),
            value_type: PhantomData,
        }
    }
}
impl<T> Clone for StateKey<T> {
    fn clone(&self) -> Self {
        Self {
            id: self.id.clone(),
            value_type: PhantomData,
        }
    }
}
impl<T> StateKey<T> {
    pub fn new() -> Self {
        Self::default()
    }
    fn address(&self) -> usize {
        Arc::as_ptr(&self.id) as usize
    }
}

impl SharedState {
    pub fn new(manager: Arc<dyn ResourceManager>) -> Self {
        Self {
            manager,
            values: Arc::new(RwLock::new(HashMap::new())),
        }
    }
    pub fn resource_manager(&self) -> &dyn ResourceManager {
        &*self.manager
    }
    pub fn set<T: Send + Sync + 'static>(&self, key: &StateKey<T>, value: T) {
        self.values
            .write()
            .expect("reload state lock")
            .insert(key.address(), (key.id.clone(), Arc::new(value)));
    }
    pub fn get<T: Send + Sync + 'static>(&self, key: &StateKey<T>) -> Option<Arc<T>> {
        self.values
            .read()
            .expect("reload state lock")
            .get(&key.address())?
            .1
            .clone()
            .downcast()
            .ok()
    }
}

pub trait PreparableReloadListener: Send + Sync + 'static {
    fn name(&self) -> &str {
        std::any::type_name::<Self>()
    }
    fn prepare_shared_state(&self, _state: &SharedState) -> io::Result<()> {
        Ok(())
    }
    fn prepare(&self, state: &SharedState) -> io::Result<Prepared>;
    fn apply(&self, state: &SharedState, prepared: Prepared) -> io::Result<()>;
}

pub trait ResourceManagerReloadListener: Send + Sync + 'static {
    fn on_resource_manager_reload(&self, manager: &dyn ResourceManager) -> io::Result<()>;
}

pub struct ApplyOnly<L>(pub L);

impl<L: ResourceManagerReloadListener> PreparableReloadListener for ApplyOnly<L> {
    fn name(&self) -> &str {
        std::any::type_name::<L>()
    }
    fn prepare(&self, _state: &SharedState) -> io::Result<Prepared> {
        Ok(Box::new(()))
    }
    fn apply(&self, state: &SharedState, _prepared: Prepared) -> io::Result<()> {
        self.0.on_resource_manager_reload(state.resource_manager())
    }
}

pub trait SimplePreparableReloadListener: Send + Sync + 'static {
    type Output: Send + 'static;
    fn prepare(&self, manager: &dyn ResourceManager) -> io::Result<Self::Output>;
    fn apply(&self, prepared: Self::Output, manager: &dyn ResourceManager) -> io::Result<()>;
}

pub struct TypedReloadListener<L>(pub L);

impl<L: SimplePreparableReloadListener> PreparableReloadListener for TypedReloadListener<L> {
    fn name(&self) -> &str {
        std::any::type_name::<L>()
    }
    fn prepare(&self, state: &SharedState) -> io::Result<Prepared> {
        Ok(Box::new(self.0.prepare(state.resource_manager())?))
    }
    fn apply(&self, state: &SharedState, prepared: Prepared) -> io::Result<()> {
        let prepared = prepared
            .downcast::<L::Output>()
            .map_err(|_| io::Error::other("wrong reload preparation type"))?;
        self.0.apply(*prepared, state.resource_manager())
    }
}

type JsonDecoder<T> = dyn Fn(Value) -> io::Result<T> + Send + Sync;
type ApplyJson<T> =
    dyn Fn(BTreeMap<ResourceId, T>, &dyn ResourceManager) -> io::Result<()> + Send + Sync;
type JsonDiagnostic = dyn Fn(&ResourceId, &io::Error) + Send + Sync;

pub struct SimpleJsonResourceReloadListener<T> {
    directory: String,
    decode: Arc<JsonDecoder<T>>,
    apply: Arc<ApplyJson<T>>,
    diagnostic: Arc<JsonDiagnostic>,
}

impl<T: Send + 'static> SimpleJsonResourceReloadListener<T> {
    pub fn new(
        directory: impl Into<String>,
        decode: impl Fn(Value) -> io::Result<T> + Send + Sync + 'static,
        apply: impl Fn(BTreeMap<ResourceId, T>, &dyn ResourceManager) -> io::Result<()>
        + Send
        + Sync
        + 'static,
    ) -> Self {
        Self {
            directory: directory.into(),
            decode: Arc::new(decode),
            apply: Arc::new(apply),
            diagnostic: Arc::new(|_, _| {}),
        }
    }
    pub fn set_diagnostic(
        &mut self,
        diagnostic: impl Fn(&ResourceId, &io::Error) + Send + Sync + 'static,
    ) {
        self.diagnostic = Arc::new(diagnostic);
    }
}

impl<T: Send + 'static> SimplePreparableReloadListener for SimpleJsonResourceReloadListener<T> {
    type Output = BTreeMap<ResourceId, T>;

    fn prepare(&self, manager: &dyn ResourceManager) -> io::Result<Self::Output> {
        let files = manager.list_resources(&self.directory, &|id| id.path().ends_with(".json"))?;
        let mut result = BTreeMap::new();
        let prefix = format!("{}/", self.directory);
        for (location, resource) in files {
            let Some(path) = location
                .path()
                .strip_prefix(&prefix)
                .and_then(|path| path.strip_suffix(".json"))
            else {
                continue;
            };
            let id = ResourceId::new(location.namespace(), path)?;
            match resource
                .open_as_reader()
                .and_then(|reader| Ok(serde_json::from_reader(reader)?))
                .and_then(|value| (self.decode)(value))
            {
                Ok(value) => {
                    if result.insert(id.clone(), value).is_some() {
                        return Err(io::Error::other(format!("duplicate JSON resource {id}")));
                    }
                }
                Err(error) => (self.diagnostic)(&location, &error),
            }
        }
        Ok(result)
    }

    fn apply(&self, prepared: Self::Output, manager: &dyn ResourceManager) -> io::Result<()> {
        (self.apply)(prepared, manager)
    }
}

#[derive(Clone, Debug)]
struct ReloadError {
    kind: io::ErrorKind,
    message: String,
}

impl From<io::Error> for ReloadError {
    fn from(error: io::Error) -> Self {
        Self {
            kind: error.kind(),
            message: error.to_string(),
        }
    }
}

#[derive(Default)]
struct Progress {
    preparation_started: AtomicUsize,
    preparation_finished: AtomicUsize,
    listeners_prepared: AtomicUsize,
    apply_started: AtomicUsize,
    apply_finished: AtomicUsize,
    listeners: usize,
}

#[derive(Default)]
struct Completion {
    result: Mutex<Option<Result<(), ReloadError>>>,
    signal: Condvar,
}

impl Completion {
    fn finish(&self, result: io::Result<()>) {
        *self.result.lock().expect("reload completion lock") =
            Some(result.map_err(ReloadError::from));
        self.signal.notify_all();
    }
}

pub trait ReloadInstance: Send + Sync {
    fn wait(&self) -> io::Result<()>;
    fn actual_progress(&self) -> f32;
    fn is_done(&self) -> bool;
    fn check_exceptions(&self) -> io::Result<()>;
}

#[derive(Clone, Debug)]
pub struct ReloadProfile {
    pub name: String,
    pub preparation: Duration,
    pub preparation_tasks: usize,
    pub application: Duration,
    pub application_tasks: usize,
}

#[derive(Clone, Debug, Default)]
pub struct ReloadTimings {
    pub elapsed: Duration,
    pub listeners: Vec<ReloadProfile>,
}

pub struct SimpleReloadInstance {
    progress: Arc<Progress>,
    completion: Arc<Completion>,
}

pub struct ProfiledReloadInstance {
    instance: SimpleReloadInstance,
    timings: Arc<Mutex<ReloadTimings>>,
}

struct ReloadRun {
    state: SharedState,
    listeners: Vec<Arc<dyn PreparableReloadListener>>,
    background: ReloadExecutor,
    application: ReloadExecutor,
    progress: Arc<Progress>,
    timings: Option<Arc<Mutex<ReloadTimings>>>,
}

pub type InitialTask = Box<dyn FnOnce() -> io::Result<()> + Send>;

impl SimpleReloadInstance {
    pub fn start(
        manager: Arc<dyn ResourceManager>,
        listeners: Vec<Arc<dyn PreparableReloadListener>>,
        background: ReloadExecutor,
        application: ReloadExecutor,
        initial: InitialTask,
    ) -> io::Result<Self> {
        Self::start_internal(manager, listeners, background, application, initial, None)
    }

    fn start_internal(
        manager: Arc<dyn ResourceManager>,
        listeners: Vec<Arc<dyn PreparableReloadListener>>,
        background: ReloadExecutor,
        application: ReloadExecutor,
        initial: InitialTask,
        timings: Option<Arc<Mutex<ReloadTimings>>>,
    ) -> io::Result<Self> {
        let progress = Arc::new(Progress {
            listeners: listeners.len(),
            ..Progress::default()
        });
        let completion = Arc::new(Completion::default());
        let state = SharedState::new(manager);
        for listener in &listeners {
            guarded(|| listener.prepare_shared_state(&state))?;
        }
        let run = ReloadRun {
            state,
            listeners,
            background,
            application,
            progress: progress.clone(),
            timings,
        };
        let done = completion.clone();
        thread::Builder::new()
            .name("resource-reload".into())
            .spawn(move || {
                let result = guarded(|| run.run(initial));
                done.finish(result);
            })?;
        Ok(Self {
            progress,
            completion,
        })
    }
}

fn guarded<T>(operation: impl FnOnce() -> io::Result<T>) -> io::Result<T> {
    catch_unwind(AssertUnwindSafe(operation)).unwrap_or_else(|panic| {
        let message = panic
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| panic.downcast_ref::<&str>().copied())
            .unwrap_or("reload task panicked");
        Err(io::Error::other(message))
    })
}

enum Preparation {
    Initial(io::Result<()>),
    Listener(usize, io::Result<Prepared>, Duration),
}

impl ReloadRun {
    fn run(self, initial: InitialTask) -> io::Result<()> {
        let start = Instant::now();

        let (sender, receiver) = mpsc::channel();
        self.progress.preparation_started.fetch_add(1, Relaxed);
        let initial_sender = sender.clone();
        let progress = self.progress.clone();
        thread::Builder::new()
            .name("resource-reload-initial".into())
            .spawn(move || {
                let result = guarded(initial);
                if result.is_ok() {
                    progress.preparation_finished.fetch_add(1, Relaxed);
                }
                let _ = initial_sender.send(Preparation::Initial(result));
            })?;

        for (index, listener) in self.listeners.iter().cloned().enumerate() {
            let sender = sender.clone();
            let state = self.state.clone();
            let progress = self.progress.clone();
            let application = self.application.clone();
            progress.preparation_started.fetch_add(1, Relaxed);
            (self.background)(Box::new(move || {
                let start = Instant::now();
                let prepared = guarded(|| listener.prepare(&state));
                let duration = start.elapsed();
                progress.preparation_finished.fetch_add(1, Relaxed);
                if prepared.is_ok() {
                    let barrier_sender = sender.clone();
                    let barrier = (application)(Box::new(move || {
                        progress.listeners_prepared.fetch_add(1, Relaxed);
                        let _ =
                            barrier_sender.send(Preparation::Listener(index, prepared, duration));
                    }));
                    if let Err(error) = barrier {
                        let _ = sender.send(Preparation::Listener(index, Err(error), duration));
                    }
                } else {
                    let _ = sender.send(Preparation::Listener(index, prepared, duration));
                }
            }))?;
        }
        drop(sender);

        let mut prepared = BTreeMap::new();
        let mut initial_result = None;
        if !self.listeners.is_empty() {
            while prepared.len() != self.listeners.len() || initial_result.is_none() {
                match receiver.recv().map_err(io::Error::other)? {
                    Preparation::Initial(result) => initial_result = Some(result),
                    Preparation::Listener(index, result, duration) => {
                        prepared.insert(index, (result?, duration));
                    }
                }
            }
            initial_result.expect("initial reload task received")?;
        }

        for (index, listener) in self.listeners.into_iter().enumerate() {
            let (value, preparation) = prepared.remove(&index).expect("prepared reload listener");
            let (sender, receiver) = mpsc::sync_channel(1);
            let progress = self.progress.clone();
            let state = self.state.clone();
            let name = listener.name().to_owned();
            progress.apply_started.fetch_add(1, Relaxed);
            (self.application)(Box::new(move || {
                let start = Instant::now();
                let result = guarded(|| listener.apply(&state, value));
                let application = start.elapsed();
                progress.apply_finished.fetch_add(1, Relaxed);
                let _ = sender.send((result, application));
            }))?;
            let (result, application) = receiver.recv().map_err(io::Error::other)?;
            result?;
            if let Some(timings) = &self.timings {
                timings
                    .lock()
                    .expect("reload timings lock")
                    .listeners
                    .push(ReloadProfile {
                        name,
                        preparation,
                        preparation_tasks: 1,
                        application,
                        application_tasks: 1,
                    });
            }
        }
        if let Some(timings) = &self.timings {
            timings.lock().expect("reload timings lock").elapsed = start.elapsed();
        }
        Ok(())
    }
}

fn result_to_io(result: &Result<(), ReloadError>) -> io::Result<()> {
    result
        .as_ref()
        .map(|_| ())
        .map_err(|error| io::Error::new(error.kind, error.message.clone()))
}

impl ReloadInstance for SimpleReloadInstance {
    fn wait(&self) -> io::Result<()> {
        let completion = &self.completion;
        let mut result = completion.result.lock().expect("reload completion lock");
        while result.is_none() {
            result = completion
                .signal
                .wait(result)
                .expect("reload completion lock");
        }
        result_to_io(result.as_ref().expect("reload result"))
    }
    fn actual_progress(&self) -> f32 {
        let p = &self.progress;
        let done = |value: &AtomicUsize| value.load(Relaxed);
        let complete = 2 * done(&p.preparation_finished)
            + 2 * done(&p.apply_finished)
            + done(&p.listeners_prepared);
        let total = 2 * done(&p.preparation_started) + 2 * done(&p.apply_started) + p.listeners;
        if total == 0 {
            0.0
        } else {
            (complete as f32 / total as f32).min(1.0)
        }
    }
    fn is_done(&self) -> bool {
        self.completion
            .result
            .lock()
            .expect("reload completion lock")
            .is_some()
    }
    fn check_exceptions(&self) -> io::Result<()> {
        self.completion
            .result
            .lock()
            .expect("reload completion lock")
            .as_ref()
            .map_or(Ok(()), result_to_io)
    }
}

impl ProfiledReloadInstance {
    pub fn start(
        manager: Arc<dyn ResourceManager>,
        listeners: Vec<Arc<dyn PreparableReloadListener>>,
        background: ReloadExecutor,
        application: ReloadExecutor,
        initial: InitialTask,
    ) -> io::Result<Self> {
        let timings = Arc::new(Mutex::new(ReloadTimings::default()));
        let instance = SimpleReloadInstance::start_internal(
            manager,
            listeners,
            background,
            application,
            initial,
            Some(timings.clone()),
        )?;
        Ok(Self { instance, timings })
    }
    pub fn timings(&self) -> ReloadTimings {
        self.timings.lock().expect("reload timings lock").clone()
    }
}

impl ReloadInstance for ProfiledReloadInstance {
    fn wait(&self) -> io::Result<()> {
        self.instance.wait()
    }
    fn actual_progress(&self) -> f32 {
        self.instance.actual_progress()
    }
    fn is_done(&self) -> bool {
        self.instance.is_done()
    }
    fn check_exceptions(&self) -> io::Result<()> {
        self.instance.check_exceptions()
    }
}

pub struct ReloadableResourceManager {
    kind: PackType,
    resources: Arc<MultiPackResourceManager>,
    listeners: Vec<Arc<dyn PreparableReloadListener>>,
}

impl ReloadableResourceManager {
    pub fn new(kind: PackType) -> Self {
        Self {
            kind,
            resources: Arc::new(MultiPackResourceManager::new(kind, Vec::new())),
            listeners: Vec::new(),
        }
    }
    pub fn register_reload_listener(&mut self, listener: Arc<dyn PreparableReloadListener>) {
        self.listeners.push(listener);
    }

    pub fn create_reload(
        &mut self,
        background: ReloadExecutor,
        application: ReloadExecutor,
        initial: InitialTask,
        packs: Vec<PackHandle>,
    ) -> io::Result<SimpleReloadInstance> {
        self.resources.close();
        self.resources = Arc::new(MultiPackResourceManager::new(self.kind, packs));
        SimpleReloadInstance::start(
            self.resources.clone(),
            self.listeners.clone(),
            background,
            application,
            initial,
        )
    }
}

impl ResourceProvider for ReloadableResourceManager {
    fn get_resource(&self, id: &ResourceId) -> Option<Resource> {
        self.resources.get_resource(id)
    }
}

impl ResourceManager for ReloadableResourceManager {
    fn namespaces(&self) -> std::collections::BTreeSet<String> {
        self.resources.namespaces()
    }
    fn get_resource_stack(&self, id: &ResourceId) -> Vec<Resource> {
        self.resources.get_resource_stack(id)
    }
    fn list_resources(&self, directory: &str, selector: &Selector<'_>) -> io::Result<ResourceMap> {
        self.resources.list_resources(directory, selector)
    }
    fn list_resource_stacks(
        &self,
        directory: &str,
        selector: &Selector<'_>,
    ) -> io::Result<ResourceStacks> {
        self.resources.list_resource_stacks(directory, selector)
    }
    fn list_packs(&self) -> Vec<PackHandle> {
        self.resources.list_packs()
    }
}

impl CloseableResourceManager for ReloadableResourceManager {
    fn close(&self) {
        self.resources.close();
    }
}

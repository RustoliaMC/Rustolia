//! LogUtils and the bounded asynchronous log appender.
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, VecDeque};
use std::fmt;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle, ThreadId};
use std::time::{Duration, Instant};

pub const FATAL_MARKER_ID: &str = "FATAL";
pub const FATAL_MARKER: &str = FATAL_MARKER_ID;

thread_local! {
    static IS_DISPATCHER: Cell<bool> = const { Cell::new(false) };
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum Level {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

pub trait LoggerContext {
    fn is_stopped(&self) -> Option<bool>;
    fn set_root_level(&mut self, level: Level);
    fn update_loggers(&mut self);
}

pub struct LogUtils;

impl LogUtils {
    pub fn is_logger_active(context: &impl LoggerContext) -> bool {
        context.is_stopped() != Some(true)
    }

    pub fn configure_root_logging_level(context: &mut impl LoggerContext, level: Level) {
        context.set_root_level(level);
        context.update_loggers();
    }

    pub fn defer<F, T>(supplier: F) -> impl fmt::Display
    where
        F: Fn() -> T,
        T: fmt::Display,
    {
        struct Deferred<F>(F);
        impl<F: Fn() -> T, T: fmt::Display> fmt::Display for Deferred<F> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                (self.0)().fmt(f)
            }
        }
        Deferred(supplier)
    }

    /// Pass the calling module with `module_path!()`.
    pub fn get_logger(caller: &str) -> &str {
        caller
    }

    pub fn get_class_logger(caller: &str) -> &str {
        caller
            .rsplit("::")
            .next()
            .unwrap_or(caller)
            .rsplit(['.', '$'])
            .next()
            .unwrap_or(caller)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LogEvent {
    pub level: Level,
    pub message: String,
    pub location: Option<String>,
    pub end_of_batch: bool,
}

impl LogEvent {
    pub fn new(level: Level, message: impl Into<String>) -> Self {
        Self {
            level,
            message: message.into(),
            location: None,
            end_of_batch: false,
        }
    }
}

pub trait Appender: Send + Sync + 'static {
    fn append(&self, event: &LogEvent) -> io::Result<()>;
    fn flush(&self) -> io::Result<()> {
        Ok(())
    }
    fn allows(&self, _event: &LogEvent) -> bool {
        true
    }
    fn requires_location(&self) -> bool {
        false
    }
    fn is_started(&self) -> bool {
        true
    }
    fn ignores_exceptions(&self) -> bool {
        false
    }
}

pub type AppenderFilter = Arc<dyn Fn(&LogEvent) -> bool + Send + Sync>;

#[derive(Clone)]
pub struct AppenderRef {
    pub name: String,
    pub level: Option<Level>,
    pub filter: Option<AppenderFilter>,
}

struct AppenderControl {
    appender: Arc<dyn Appender>,
    level: Option<Level>,
    filter: Option<AppenderFilter>,
}

impl AppenderControl {
    fn new(appender: Arc<dyn Appender>) -> Self {
        Self {
            appender,
            level: None,
            filter: None,
        }
    }

    fn append(&self, event: &LogEvent) -> bool {
        thread_local! {
            static ACTIVE: RefCell<Vec<*const AppenderControl>> = const { RefCell::new(Vec::new()) };
        }

        call(|| {
            if self.filter.as_ref().is_some_and(|allows| !allows(event))
                || self.level.is_some_and(|level| event.level < level)
            {
                return Ok(());
            }
            let control = std::ptr::from_ref(self);
            let entered = ACTIVE.with_borrow_mut(|active| {
                if active.contains(&control) {
                    false
                } else {
                    active.push(control);
                    true
                }
            });
            if entered {
                let succeeded = call(|| {
                    if !self.appender.is_started() && !self.appender.ignores_exceptions() {
                        return Err(io::Error::other("Appender is not active"));
                    }
                    if self.appender.allows(event)
                        && !call(|| self.appender.append(event))
                        && !self.appender.ignores_exceptions()
                    {
                        return Err(io::Error::other("Appender failed"));
                    }
                    Ok(())
                });
                ACTIVE.with_borrow_mut(|active| {
                    active.pop();
                });
                if !succeeded {
                    return Err(io::Error::other("Appender failed"));
                }
            }
            Ok(())
        })
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum QueueFullRoute {
    Enqueue,
    Synchronous,
    Discard,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AppendStatus {
    Queued,
    Synchronous,
    Discarded,
    ErrorAppender,
    Filtered,
    Inactive,
}

pub struct AsyncAppenderConfig {
    pub buffer_size: usize,
    pub blocking: bool,
    pub include_location: bool,
    pub shutdown_timeout: Option<Duration>,
    pub queue_full: fn(Level) -> QueueFullRoute,
    pub filter: Option<AppenderFilter>,
}

impl Default for AsyncAppenderConfig {
    fn default() -> Self {
        Self {
            buffer_size: 1024,
            blocking: true,
            include_location: false,
            shutdown_timeout: None,
            queue_full: |_| QueueFullRoute::Enqueue,
            filter: None,
        }
    }
}

enum Pending {
    Event(LogEvent),
    Flush(mpsc::Sender<bool>),
    Stop,
}

struct Queue {
    pending: VecDeque<Pending>,
    stopping: bool,
    stopped: bool,
}

pub struct AsyncAppenderEventDispatcher {
    queue: Mutex<Queue>,
    wake: Condvar,
    appenders: Vec<AppenderControl>,
    error: Option<AppenderControl>,
    capacity: usize,
}

impl AsyncAppenderEventDispatcher {
    fn new(
        capacity: usize,
        appenders: Vec<AppenderControl>,
        error: Option<AppenderControl>,
    ) -> Self {
        Self {
            queue: Mutex::new(Queue {
                pending: VecDeque::new(),
                stopping: false,
                stopped: false,
            }),
            wake: Condvar::new(),
            appenders,
            error,
            capacity,
        }
    }

    fn run(&self) {
        IS_DISPATCHER.set(true);
        let mut queue = self.queue.lock().unwrap();
        loop {
            queue = self
                .wake
                .wait_while(queue, |queue| queue.pending.is_empty() && !queue.stopping)
                .unwrap();
            let Some(item) = queue.pending.pop_front() else {
                queue.stopped = true;
                self.wake.notify_all();
                break;
            };
            let end_of_batch = queue.pending.is_empty();
            self.wake.notify_all();
            drop(queue);
            match item {
                Pending::Event(mut event) => {
                    event.end_of_batch = end_of_batch;
                    self.dispatch(&event);
                }
                Pending::Flush(sender) => {
                    let _ = sender.send(self.flush_outputs());
                }
                Pending::Stop => {}
            }
            queue = self.queue.lock().unwrap();
        }
    }

    pub fn dispatch(&self, event: &LogEvent) {
        let mut succeeded = false;
        for appender in &self.appenders {
            succeeded |= appender.append(event);
        }
        if !succeeded && let Some(error) = &self.error {
            error.append(event);
        }
    }

    fn flush_outputs(&self) -> bool {
        let mut flushed = true;
        for appender in self.appenders.iter().chain(&self.error) {
            flushed &= call(|| appender.appender.flush());
        }
        flushed
    }

    fn enqueue(&self, queue: &mut Queue, item: Pending) {
        queue.pending.push_back(item);
        self.wake.notify_all();
    }

    fn wait_for_space<'a>(
        &self,
        queue: std::sync::MutexGuard<'a, Queue>,
        timeout: Option<Duration>,
    ) -> std::sync::MutexGuard<'a, Queue> {
        let full = |queue: &mut Queue| queue.pending.len() >= self.capacity && !queue.stopped;
        match timeout {
            Some(timeout) => {
                self.wake
                    .wait_timeout_while(queue, timeout, full)
                    .unwrap()
                    .0
            }
            None => self.wake.wait_while(queue, full).unwrap(),
        }
    }
}

fn call(operation: impl FnOnce() -> io::Result<()>) -> bool {
    catch_unwind(AssertUnwindSafe(operation)).is_ok_and(|result| result.is_ok())
}

pub struct AsyncAppender {
    dispatcher: Arc<AsyncAppenderEventDispatcher>,
    config: AsyncAppenderConfig,
    error_ref: Option<String>,
    appender_refs: Vec<String>,
    worker_id: ThreadId,
    worker: Mutex<Option<JoinHandle<()>>>,
}

impl AsyncAppender {
    pub fn start(
        name: &str,
        config: AsyncAppenderConfig,
        appenders: Vec<Arc<dyn Appender>>,
        error: Option<Arc<dyn Appender>>,
    ) -> io::Result<Self> {
        Self::start_controls(
            name,
            config,
            appenders.into_iter().map(AppenderControl::new).collect(),
            error.map(AppenderControl::new),
            None,
            Vec::new(),
        )
    }

    pub fn start_named(
        name: &str,
        config: AsyncAppenderConfig,
        references: &[AppenderRef],
        error_ref: Option<&str>,
        registry: &BTreeMap<String, Arc<dyn Appender>>,
    ) -> io::Result<Self> {
        let appenders = references
            .iter()
            .filter_map(|reference| {
                Some(AppenderControl {
                    appender: registry.get(&reference.name)?.clone(),
                    level: reference.level,
                    filter: reference.filter.clone(),
                })
            })
            .collect();
        let error = error_ref
            .and_then(|name| registry.get(name))
            .cloned()
            .map(AppenderControl::new);
        Self::start_controls(
            name,
            config,
            appenders,
            error,
            error_ref.map(str::to_owned),
            references
                .iter()
                .map(|reference| reference.name.clone())
                .collect(),
        )
    }

    fn start_controls(
        name: &str,
        config: AsyncAppenderConfig,
        appenders: Vec<AppenderControl>,
        error: Option<AppenderControl>,
        error_ref: Option<String>,
        appender_refs: Vec<String>,
    ) -> io::Result<Self> {
        if config.buffer_size == 0 || appenders.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Async appender requires a positive queue capacity and a primary appender",
            ));
        }
        let dispatcher = Arc::new(AsyncAppenderEventDispatcher::new(
            config.buffer_size,
            appenders,
            error,
        ));
        let worker_dispatcher = dispatcher.clone();
        static THREAD_COUNTER: AtomicU64 = AtomicU64::new(0);
        let id = THREAD_COUNTER
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        let worker = thread::Builder::new()
            .name(format!("AsyncAppenderEventDispatcher-{id}-{name}"))
            .spawn(move || worker_dispatcher.run())?;
        Ok(Self {
            dispatcher,
            config,
            error_ref,
            appender_refs,
            worker_id: worker.thread().id(),
            worker: Mutex::new(Some(worker)),
        })
    }

    pub fn queue_capacity(&self) -> usize {
        self.config.buffer_size
    }
    pub fn queue_size(&self) -> usize {
        self.dispatcher.queue.lock().unwrap().pending.len()
    }
    pub fn queue_remaining_capacity(&self) -> usize {
        self.queue_capacity() - self.queue_size()
    }
    pub fn is_blocking(&self) -> bool {
        self.config.blocking
    }
    pub fn includes_location(&self) -> bool {
        self.config.include_location
    }

    pub fn error_ref(&self) -> Option<&str> {
        self.error_ref.as_deref()
    }

    pub fn appender_ref_names(&self) -> &[String] {
        &self.appender_refs
    }

    pub fn appenders(&self) -> impl Iterator<Item = &Arc<dyn Appender>> {
        self.dispatcher
            .appenders
            .iter()
            .map(|control| &control.appender)
    }

    pub fn requires_location(&self) -> bool {
        self.includes_location()
            && self
                .dispatcher
                .appenders
                .iter()
                .chain(&self.dispatcher.error)
                .any(|control| control.appender.requires_location())
    }

    fn on_dispatcher_thread(&self) -> bool {
        self.worker_id == thread::current().id()
    }

    pub fn append(&self, event: LogEvent) -> AppendStatus {
        self.append_at_depth(event, 0)
    }

    pub fn append_at_depth(&self, event: LogEvent, recursion_depth: usize) -> AppendStatus {
        self.try_append_at_depth(event, recursion_depth)
            .unwrap_or_else(|error| match error.kind() {
                io::ErrorKind::NotConnected => AppendStatus::Inactive,
                _ => AppendStatus::Discarded,
            })
    }

    pub fn try_append(&self, event: LogEvent) -> io::Result<AppendStatus> {
        self.try_append_at_depth(event, 0)
    }

    pub fn try_append_at_depth(
        &self,
        mut event: LogEvent,
        recursion_depth: usize,
    ) -> io::Result<AppendStatus> {
        let dispatch = &self.dispatcher;
        if self
            .config
            .filter
            .as_ref()
            .is_some_and(|allows| !allows(&event))
        {
            return Ok(AppendStatus::Filtered);
        }
        let mut queue = dispatch.queue.lock().unwrap();
        if queue.stopping {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "Async appender is not active",
            ));
        }
        let full = queue.pending.len() >= self.queue_capacity();
        let recursive = full && self.config.blocking && recursion_depth > 1;
        if !recursive && !self.config.include_location {
            event.location = None;
        }
        if !full {
            dispatch.enqueue(&mut queue, Pending::Event(event));
            return Ok(AppendStatus::Queued);
        }
        if !self.config.blocking {
            drop(queue);
            return match &dispatch.error {
                Some(error) if error.append(&event) => Ok(AppendStatus::ErrorAppender),
                Some(_) => Err(io::Error::other("Error appender failed")),
                None => Ok(AppendStatus::Discarded),
            };
        }
        // The policy is supplied by the host and may itself log.
        drop(queue);
        let route = if recursive {
            QueueFullRoute::Synchronous
        } else {
            (self.config.queue_full)(event.level)
        };
        match route {
            QueueFullRoute::Enqueue if !IS_DISPATCHER.get() => {
                let mut queue = dispatch.wait_for_space(dispatch.queue.lock().unwrap(), None);
                if queue.stopped {
                    return Err(io::Error::new(
                        io::ErrorKind::NotConnected,
                        "Async appender is not active",
                    ));
                }
                dispatch.enqueue(&mut queue, Pending::Event(event));
                Ok(AppendStatus::Queued)
            }
            QueueFullRoute::Enqueue | QueueFullRoute::Synchronous => {
                event.end_of_batch = dispatch.queue.lock().unwrap().pending.is_empty();
                dispatch.dispatch(&event);
                Ok(AppendStatus::Synchronous)
            }
            QueueFullRoute::Discard => Ok(AppendStatus::Discarded),
        }
    }

    /// Flushes events already in the queue and then the destination streams.
    pub fn flush(&self, timeout: Option<Duration>) -> bool {
        let dispatch = &self.dispatcher;
        let timeout = timeout.filter(|limit| !limit.is_zero());
        let started = Instant::now();
        let queue = dispatch.queue.lock().unwrap();
        if queue.stopping {
            return true;
        }
        if self.on_dispatcher_thread() {
            drop(queue);
            return dispatch.flush_outputs();
        }
        let mut queue = dispatch.wait_for_space(queue, timeout);
        if queue.stopped {
            drop(queue);
            return dispatch.flush_outputs();
        }
        if queue.pending.len() >= self.queue_capacity() {
            return false;
        }
        let (send, receive) = mpsc::channel();
        dispatch.enqueue(&mut queue, Pending::Flush(send));
        drop(queue);
        match timeout {
            Some(limit) => limit
                .checked_sub(started.elapsed())
                .filter(|remaining| !remaining.is_zero())
                .is_some_and(|remaining| receive.recv_timeout(remaining).unwrap_or(false)),
            None => receive.recv().unwrap_or(false),
        }
    }

    pub fn stop(&self) -> bool {
        let dispatch = &self.dispatcher;
        let mut queue = dispatch.queue.lock().unwrap();
        if !queue.stopping {
            queue.stopping = true;
            if queue.pending.len() < self.queue_capacity() {
                dispatch.enqueue(&mut queue, Pending::Stop);
            } else {
                dispatch.wake.notify_all();
            }
        }
        if self.on_dispatcher_thread() {
            return true;
        }
        let queue = match self
            .config
            .shutdown_timeout
            .filter(|limit| !limit.is_zero())
        {
            Some(timeout) => {
                dispatch
                    .wake
                    .wait_timeout_while(queue, timeout, |queue| !queue.stopped)
                    .unwrap()
                    .0
            }
            None => dispatch
                .wake
                .wait_while(queue, |queue| !queue.stopped)
                .unwrap(),
        };
        if !queue.stopped {
            return true;
        }
        drop(queue);
        let worker = self.worker.lock().unwrap().take();
        worker.is_none_or(|worker| worker.join().is_ok())
    }
}

impl Drop for AsyncAppender {
    fn drop(&mut self) {
        if !self.dispatcher.queue.lock().unwrap().stopping {
            self.stop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logger_context_and_lazy_display() {
        struct Context(Option<Level>, bool);
        impl LoggerContext for Context {
            fn is_stopped(&self) -> Option<bool> {
                None
            }
            fn set_root_level(&mut self, level: Level) {
                self.0 = Some(level);
            }
            fn update_loggers(&mut self) {
                self.1 = true;
            }
        }
        let mut ctx = Context(None, false);
        LogUtils::configure_root_logging_level(&mut ctx, Level::Debug);
        assert_eq!((ctx.0, ctx.1), (Some(Level::Debug), true));
        assert!(LogUtils::is_logger_active(&ctx));
        assert_eq!(LogUtils::get_class_logger("foo::Logger"), "Logger");
        let calls = Cell::new(0);
        let display = LogUtils::defer(|| {
            calls.set(calls.get() + 1);
            123
        });
        assert_eq!(calls.get(), 0);
        assert_eq!(display.to_string(), "123");
        assert_eq!(calls.get(), 1);
    }

    #[test]
    fn dispatcher_flush_barrier_fallback_and_stop() {
        #[derive(Default)]
        struct Sink(Mutex<Vec<String>>);
        impl Appender for Sink {
            fn append(&self, event: &LogEvent) -> io::Result<()> {
                assert!(event.location.is_none());
                self.0.lock().unwrap().push(event.message.clone());
                Ok(())
            }
            fn flush(&self) -> io::Result<()> {
                self.0.lock().unwrap().push("flush".into());
                Ok(())
            }
        }
        struct Failed;
        impl Appender for Failed {
            fn append(&self, _: &LogEvent) -> io::Result<()> {
                Err(io::Error::other("failed"))
            }
        }
        let fallback = Arc::new(Sink::default());
        let appender = AsyncAppender::start(
            "test",
            AsyncAppenderConfig {
                buffer_size: 1,
                shutdown_timeout: Some(Duration::ZERO),
                ..Default::default()
            },
            vec![Arc::new(Failed)],
            Some(fallback.clone()),
        )
        .unwrap();
        let mut event = LogEvent::new(Level::Info, "one");
        event.location = Some("caller".into());
        assert_eq!(appender.append(event), AppendStatus::Queued);
        assert!(appender.flush(Some(Duration::from_secs(5))));
        assert_eq!(*fallback.0.lock().unwrap(), ["one", "flush"]);
        assert_eq!(
            appender.append(LogEvent::new(Level::Info, "two")),
            AppendStatus::Queued
        );
        assert!(appender.stop());
        assert_eq!(
            appender.append(LogEvent::new(Level::Info, "ignored")),
            AppendStatus::Inactive
        );
        assert_eq!(*fallback.0.lock().unwrap(), ["one", "flush", "two"]);
    }
    #[derive(Default)]
    struct Recorder(Mutex<Vec<LogEvent>>);

    impl Appender for Recorder {
        fn append(&self, event: &LogEvent) -> io::Result<()> {
            self.0.lock().unwrap().push(event.clone());
            Ok(())
        }

        fn requires_location(&self) -> bool {
            true
        }

        fn allows(&self, event: &LogEvent) -> bool {
            event.message != "sink denied"
        }
    }

    struct GatedSink {
        events: Recorder,
        entered: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
    }

    impl GatedSink {
        fn new() -> (Arc<Self>, mpsc::Receiver<()>, mpsc::Sender<()>) {
            let (enter, entered) = mpsc::channel();
            let (release, resume) = mpsc::channel();
            let sink = Arc::new(Self {
                events: Recorder::default(),
                entered: enter,
                release: Mutex::new(resume),
            });
            (sink, entered, release)
        }
    }

    impl Appender for GatedSink {
        fn append(&self, event: &LogEvent) -> io::Result<()> {
            if event.message == "hold" {
                self.entered.send(()).unwrap();
                self.release
                    .lock()
                    .unwrap()
                    .recv_timeout(TEST_TIMEOUT)
                    .map_err(io::Error::other)?;
            }
            self.events.append(event)
        }
    }

    const TEST_TIMEOUT: Duration = Duration::from_secs(5);

    #[test]
    fn logger_names_marker_and_supplier_follow_the_caller() {
        assert_eq!(FATAL_MARKER_ID, "FATAL");
        assert_eq!(FATAL_MARKER, FATAL_MARKER_ID);
        assert_eq!(
            LogUtils::get_logger("test::Outer::Worker"),
            "test::Outer::Worker"
        );
        assert_eq!(LogUtils::get_class_logger("test::Outer::Worker"), "Worker");
        assert_eq!(LogUtils::get_class_logger("test.Outer$Worker"), "Worker");
        let count = Cell::new(0);
        let lazy = LogUtils::defer(|| {
            count.set(count.get() + 1);
            count.get()
        });
        assert_eq!(count.get(), 0);
        assert_eq!(lazy.to_string(), "1");
        assert_eq!(lazy.to_string(), "2");
    }

    #[test]
    fn named_refs_apply_filters_levels_and_location_requirements() {
        let sink = Arc::new(Recorder::default());
        let fallback = Arc::new(Recorder::default());
        let registry: BTreeMap<String, Arc<dyn Appender>> = BTreeMap::from([
            ("sink".into(), sink.clone() as Arc<dyn Appender>),
            ("fallback".into(), fallback.clone() as Arc<dyn Appender>),
        ]);
        let refs = [
            AppenderRef {
                name: "missing".into(),
                level: None,
                filter: None,
            },
            AppenderRef {
                name: "sink".into(),
                level: Some(Level::Warn),
                filter: Some(Arc::new(|event| event.message != "ref denied")),
            },
        ];
        let appender = AsyncAppender::start_named(
            "named",
            AsyncAppenderConfig {
                include_location: true,
                filter: Some(Arc::new(|event| event.message != "async denied")),
                ..Default::default()
            },
            &refs,
            Some("fallback"),
            &registry,
        )
        .unwrap();
        assert_eq!(appender.error_ref(), Some("fallback"));
        assert_eq!(appender.appender_ref_names(), ["missing", "sink"]);
        assert_eq!(appender.appenders().count(), 1);
        assert!(appender.requires_location());
        let mut allowed = LogEvent::new(Level::Error, "keep");
        allowed.location = Some("caller".into());
        assert_eq!(appender.append(allowed), AppendStatus::Queued);
        for (level, message) in [
            (Level::Info, "threshold"),
            (Level::Warn, "ref denied"),
            (Level::Warn, "sink denied"),
        ] {
            assert_eq!(
                appender.append(LogEvent::new(level, message)),
                AppendStatus::Queued
            );
        }
        assert_eq!(
            appender.append(LogEvent::new(Level::Warn, "async denied")),
            AppendStatus::Filtered
        );
        assert!(appender.flush(Some(Duration::ZERO)));
        assert_eq!(sink.0.lock().unwrap().len(), 1);
        assert_eq!(
            sink.0.lock().unwrap()[0].location.as_deref(),
            Some("caller")
        );
        assert!(fallback.0.lock().unwrap().is_empty());
        assert!(
            AsyncAppender::start_named(
                "missing",
                AsyncAppenderConfig::default(),
                &refs[..1],
                None,
                &registry
            )
            .is_err()
        );
    }

    #[test]
    fn nonblocking_overflow_uses_error_ref_with_the_event_snapshot() {
        let (sink, entered, release) = GatedSink::new();
        let fallback = Arc::new(Recorder::default());
        let appender = AsyncAppender::start(
            "nonblocking",
            AsyncAppenderConfig {
                buffer_size: 1,
                blocking: false,
                queue_full: |_| panic!("nonblocking overflow must bypass the policy"),
                ..Default::default()
            },
            vec![sink.clone()],
            Some(fallback.clone()),
        )
        .unwrap();
        assert!(!appender.is_blocking());
        assert!(!appender.requires_location());
        assert_eq!(
            appender.append(LogEvent::new(Level::Info, "hold")),
            AppendStatus::Queued
        );
        entered.recv_timeout(TEST_TIMEOUT).unwrap();
        assert_eq!(
            appender.append(LogEvent::new(Level::Info, "queued")),
            AppendStatus::Queued
        );
        assert_eq!(appender.queue_size(), 1);
        assert_eq!(appender.queue_remaining_capacity(), 0);
        let overflow = LogEvent {
            location: Some("caller".into()),
            end_of_batch: true,
            ..LogEvent::new(Level::Error, "overflow")
        };
        assert_eq!(appender.append(overflow), AppendStatus::ErrorAppender);
        {
            let events = fallback.0.lock().unwrap();
            assert!(events[0].location.is_none());
            assert!(events[0].end_of_batch);
        }
        release.send(()).unwrap();
        assert!(appender.stop());
        assert_eq!(sink.events.0.lock().unwrap().len(), 2);
        assert!(sink.events.0.lock().unwrap()[1].end_of_batch);
    }

    #[test]
    fn fallible_append_reports_failed_fallback_and_inactive_lifecycle() {
        let (sink, entered, release) = GatedSink::new();
        struct Failed;
        impl Appender for Failed {
            fn append(&self, _: &LogEvent) -> io::Result<()> {
                Err(io::Error::other("fallback failure"))
            }
        }
        let appender = AsyncAppender::start(
            "failed-fallback",
            AsyncAppenderConfig {
                buffer_size: 1,
                blocking: false,
                ..Default::default()
            },
            vec![sink],
            Some(Arc::new(Failed)),
        )
        .unwrap();
        assert_eq!(
            appender
                .try_append(LogEvent::new(Level::Info, "hold"))
                .unwrap(),
            AppendStatus::Queued
        );
        entered.recv_timeout(TEST_TIMEOUT).unwrap();
        assert_eq!(
            appender
                .try_append(LogEvent::new(Level::Info, "queued"))
                .unwrap(),
            AppendStatus::Queued
        );
        assert_eq!(
            appender
                .try_append(LogEvent::new(Level::Info, "overflow"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::Other
        );
        release.send(()).unwrap();
        assert!(appender.stop());
        assert_eq!(
            appender
                .try_append(LogEvent::new(Level::Info, "stopped"))
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotConnected
        );
    }

    #[test]
    fn blocking_routes_distinguish_policy_mementos_and_recursive_originals() {
        let (sink, entered, release) = GatedSink::new();
        let appender = AsyncAppender::start(
            "blocking",
            AsyncAppenderConfig {
                buffer_size: 1,
                queue_full: |level| match level {
                    Level::Trace => QueueFullRoute::Discard,
                    Level::Error => QueueFullRoute::Synchronous,
                    _ => QueueFullRoute::Enqueue,
                },
                ..Default::default()
            },
            vec![sink.clone()],
            None,
        )
        .unwrap();
        assert_eq!(
            appender.append(LogEvent::new(Level::Info, "hold")),
            AppendStatus::Queued
        );
        entered.recv_timeout(TEST_TIMEOUT).unwrap();
        assert_eq!(
            appender.append(LogEvent::new(Level::Info, "queued")),
            AppendStatus::Queued
        );
        assert_eq!(
            appender.append(LogEvent::new(Level::Trace, "discard")),
            AppendStatus::Discarded
        );
        for (depth, level, message) in [(0, Level::Error, "sync"), (2, Level::Trace, "recursive")] {
            let event = LogEvent {
                location: Some("caller".into()),
                ..LogEvent::new(level, message)
            };
            assert_eq!(
                appender.append_at_depth(event, depth),
                AppendStatus::Synchronous
            );
        }
        {
            let events = sink.events.0.lock().unwrap();
            assert_eq!(events[0].message, "sync");
            assert!(events[0].location.is_none());
            assert_eq!(events[1].message, "recursive");
            assert_eq!(events[1].location.as_deref(), Some("caller"));
            assert!(events.iter().all(|event| !event.end_of_batch));
        }
        assert!(!appender.flush(Some(Duration::from_millis(1))));
        thread::scope(|scope| {
            let producer = scope.spawn(|| appender.append(LogEvent::new(Level::Info, "blocked")));
            release.send(()).unwrap();
            assert_eq!(producer.join().unwrap(), AppendStatus::Queued);
        });
        assert!(appender.stop());
        let events = sink.events.0.lock().unwrap();
        assert_eq!(
            events
                .iter()
                .map(|event| event.message.as_str())
                .collect::<Vec<_>>(),
            ["sync", "recursive", "hold", "queued", "blocked"]
        );
    }

    #[test]
    fn stop_barrier_drains_pending_events_after_a_timed_join() {
        let (sink, entered, release) = GatedSink::new();
        let appender = AsyncAppender::start(
            "timed-stop",
            AsyncAppenderConfig {
                buffer_size: 3,
                shutdown_timeout: Some(Duration::from_millis(1)),
                ..Default::default()
            },
            vec![sink.clone()],
            None,
        )
        .unwrap();
        assert_eq!(
            appender.append(LogEvent::new(Level::Info, "hold")),
            AppendStatus::Queued
        );
        entered.recv_timeout(TEST_TIMEOUT).unwrap();
        assert_eq!(
            appender.append(LogEvent::new(Level::Info, "before stop")),
            AppendStatus::Queued
        );
        assert!(appender.stop());
        assert_eq!(appender.queue_size(), 2);
        assert!(appender.flush(None));
        assert_eq!(
            appender.append(LogEvent::new(Level::Info, "after stop")),
            AppendStatus::Inactive
        );
        let dispatcher = &appender.dispatcher;
        // An already admitted producer can publish while the dispatcher is draining.
        dispatcher.enqueue(
            &mut dispatcher.queue.lock().unwrap(),
            Pending::Event(LogEvent::new(Level::Info, "in flight")),
        );
        release.send(()).unwrap();
        let (state, _) = dispatcher
            .wake
            .wait_timeout_while(dispatcher.queue.lock().unwrap(), TEST_TIMEOUT, |state| {
                !state.stopped
            })
            .unwrap();
        assert!(state.stopped);
        assert!(state.pending.is_empty());
        drop(state);
        assert!(appender.stop());
        let events = sink.events.0.lock().unwrap();
        assert_eq!(events.len(), 3);
        assert_eq!(events[1].message, "before stop");
        assert!(!events[1].end_of_batch);
        assert_eq!(events[2].message, "in flight");
        assert!(events[2].end_of_batch);
    }

    #[test]
    fn dispatcher_isolates_failures_and_falls_back_only_without_success() {
        struct Panics;
        impl Appender for Panics {
            fn append(&self, _: &LogEvent) -> io::Result<()> {
                panic!("sink panic");
            }
        }
        struct Fails;
        impl Appender for Fails {
            fn append(&self, _: &LogEvent) -> io::Result<()> {
                Err(io::Error::other("broken"))
            }
        }
        let good = Arc::new(Recorder::default());
        let fallback = Arc::new(Recorder::default());
        let mut dispatcher = AsyncAppenderEventDispatcher::new(
            1,
            vec![
                AppenderControl::new(Arc::new(Panics)),
                AppenderControl::new(good.clone()),
            ],
            Some(AppenderControl::new(fallback.clone())),
        );
        dispatcher.dispatch(&LogEvent::new(Level::Warn, "primary"));
        assert_eq!(good.0.lock().unwrap()[0].message, "primary");
        assert!(fallback.0.lock().unwrap().is_empty());
        dispatcher
            .appenders
            .push(AppenderControl::new(Arc::new(Fails)));
        dispatcher.appenders.remove(1);
        dispatcher.dispatch(&LogEvent::new(Level::Error, "fallback"));
        assert_eq!(fallback.0.lock().unwrap()[0].message, "fallback");
        dispatcher.error = Some(AppenderControl::new(Arc::new(Panics)));
        dispatcher.dispatch(&LogEvent::new(Level::Error, "all failed"));
    }

    #[test]
    fn dispatcher_thread_routes_full_queue_without_recursing_into_the_same_control() {
        use std::sync::{OnceLock, Weak};

        struct Reentrant {
            parent: OnceLock<Weak<AsyncAppender>>,
            entered: mpsc::Sender<()>,
            resume: Mutex<mpsc::Receiver<()>>,
            result: mpsc::Sender<AppendStatus>,
            calls: AtomicU64,
        }

        impl Appender for Reentrant {
            fn append(&self, event: &LogEvent) -> io::Result<()> {
                self.calls.fetch_add(1, Ordering::Relaxed);
                if event.message == "hold" {
                    self.entered.send(()).unwrap();
                    self.resume
                        .lock()
                        .unwrap()
                        .recv_timeout(TEST_TIMEOUT)
                        .unwrap();
                    let appender = self.parent.get().unwrap().upgrade().unwrap();
                    self.result
                        .send(appender.append(LogEvent::new(Level::Info, "nested")))
                        .unwrap();
                }
                Ok(())
            }
        }

        let (enter, entered) = mpsc::channel();
        let (resume, release) = mpsc::channel();
        let (result, status) = mpsc::channel();
        let reentrant = Arc::new(Reentrant {
            parent: OnceLock::new(),
            entered: enter,
            resume: Mutex::new(release),
            result,
            calls: AtomicU64::new(0),
        });
        let recorder = Arc::new(Recorder::default());
        let appender = Arc::new(
            AsyncAppender::start(
                "dispatcher",
                AsyncAppenderConfig {
                    buffer_size: 1,
                    ..Default::default()
                },
                vec![reentrant.clone(), recorder.clone()],
                None,
            )
            .unwrap(),
        );
        assert!(reentrant.parent.set(Arc::downgrade(&appender)).is_ok());
        assert_eq!(
            appender.append(LogEvent::new(Level::Info, "hold")),
            AppendStatus::Queued
        );
        entered.recv_timeout(TEST_TIMEOUT).unwrap();
        assert_eq!(
            appender.append(LogEvent::new(Level::Info, "queued")),
            AppendStatus::Queued
        );
        resume.send(()).unwrap();
        assert_eq!(
            status.recv_timeout(TEST_TIMEOUT).unwrap(),
            AppendStatus::Synchronous
        );
        assert!(appender.stop());
        let events = recorder.0.lock().unwrap();
        assert_eq!(
            events
                .iter()
                .map(|event| event.message.as_str())
                .collect::<Vec<_>>(),
            ["nested", "hold", "queued"]
        );
        assert!(!events[0].end_of_batch);
        assert_eq!(reentrant.calls.load(Ordering::Relaxed), 2);
    }
}

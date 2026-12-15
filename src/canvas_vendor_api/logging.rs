//! LogUtils and the bounded asynchronous log appender.
use std::collections::VecDeque;
use std::fmt;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Condvar, Mutex, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const FATAL_MARKER: &str = "FATAL";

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
        caller.rsplit("::").next().unwrap_or(caller)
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
    Inactive,
}

pub struct AsyncAppenderConfig {
    pub buffer_size: usize,
    pub blocking: bool,
    pub include_location: bool,
    pub shutdown_timeout: Option<Duration>,
    pub queue_full: fn(Level) -> QueueFullRoute,
}

impl Default for AsyncAppenderConfig {
    fn default() -> Self {
        Self {
            buffer_size: 1024,
            blocking: true,
            include_location: false,
            shutdown_timeout: None,
            queue_full: |_| QueueFullRoute::Enqueue,
        }
    }
}

enum Pending {
    Event(LogEvent),
    Flush(mpsc::Sender<bool>),
}

struct Queue {
    pending: VecDeque<Pending>,
    stopping: bool,
    stopped: bool,
}

pub struct AsyncAppenderEventDispatcher {
    queue: Mutex<Queue>,
    wake: Condvar,
    appenders: Vec<Arc<dyn Appender>>,
    error: Option<Arc<dyn Appender>>,
    capacity: usize,
}

impl AsyncAppenderEventDispatcher {
    fn new(
        capacity: usize,
        appenders: Vec<Arc<dyn Appender>>,
        error: Option<Arc<dyn Appender>>,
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
            }
            queue = self.queue.lock().unwrap();
        }
    }

    pub fn dispatch(&self, event: &LogEvent) {
        let mut succeeded = false;
        for appender in &self.appenders {
            succeeded |= call(|| appender.append(event));
        }
        if !succeeded {
            self.dispatch_error(event);
        }
    }

    fn dispatch_error(&self, event: &LogEvent) -> bool {
        self.error
            .as_ref()
            .is_some_and(|appender| call(|| appender.append(event)))
    }

    fn flush_outputs(&self) -> bool {
        let mut flushed = true;
        for appender in self.appenders.iter().chain(&self.error) {
            flushed &= call(|| appender.flush());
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
        let full = |queue: &mut Queue| queue.pending.len() >= self.capacity && !queue.stopping;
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
    worker: Option<JoinHandle<()>>,
}

impl AsyncAppender {
    pub fn start(
        name: &str,
        config: AsyncAppenderConfig,
        appenders: Vec<Arc<dyn Appender>>,
        error: Option<Arc<dyn Appender>>,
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
        let worker = thread::Builder::new()
            .name(format!("AsyncAppender-{name}"))
            .spawn(move || worker_dispatcher.run())?;
        Ok(Self {
            dispatcher,
            config,
            worker: Some(worker),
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

    fn on_dispatcher_thread(&self) -> bool {
        self.worker
            .as_ref()
            .is_some_and(|worker| worker.thread().id() == thread::current().id())
    }

    pub fn append(&self, event: LogEvent) -> AppendStatus {
        self.append_at_depth(event, 0)
    }

    pub fn append_at_depth(&self, mut event: LogEvent, recursion_depth: usize) -> AppendStatus {
        let dispatch = &self.dispatcher;
        if !self.config.include_location {
            event.location = None;
        }
        let mut queue = dispatch.queue.lock().unwrap();
        if queue.stopping {
            return AppendStatus::Inactive;
        }
        if queue.pending.len() < self.queue_capacity() {
            dispatch.enqueue(&mut queue, Pending::Event(event));
            return AppendStatus::Queued;
        }
        if !self.config.blocking {
            drop(queue);
            return if dispatch.dispatch_error(&event) {
                AppendStatus::ErrorAppender
            } else {
                AppendStatus::Discarded
            };
        }
        // The policy is supplied by the host and may itself log.
        drop(queue);
        let route = if recursion_depth > 1 || self.on_dispatcher_thread() {
            QueueFullRoute::Synchronous
        } else {
            (self.config.queue_full)(event.level)
        };
        match route {
            QueueFullRoute::Enqueue => {
                let mut queue = dispatch.wait_for_space(dispatch.queue.lock().unwrap(), None);
                if queue.stopping {
                    return AppendStatus::Inactive;
                }
                dispatch.enqueue(&mut queue, Pending::Event(event));
                AppendStatus::Queued
            }
            QueueFullRoute::Synchronous => {
                event.end_of_batch = dispatch.queue.lock().unwrap().pending.is_empty();
                dispatch.dispatch(&event);
                AppendStatus::Synchronous
            }
            QueueFullRoute::Discard => AppendStatus::Discarded,
        }
    }

    /// Flushes events already in the queue and then the destination streams.
    pub fn flush(&self, timeout: Option<Duration>) -> bool {
        let dispatch = &self.dispatcher;
        if self.on_dispatcher_thread() {
            return dispatch.flush_outputs();
        }
        let started = Instant::now();
        let mut queue = dispatch.wait_for_space(dispatch.queue.lock().unwrap(), timeout);
        if queue.stopping {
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
            Some(limit) => receive
                .recv_timeout(limit.saturating_sub(started.elapsed()))
                .unwrap_or(false),
            None => receive.recv().unwrap_or(false),
        }
    }

    pub fn stop(&mut self) -> bool {
        let dispatch = &self.dispatcher;
        let mut queue = dispatch.queue.lock().unwrap();
        queue.stopping = true;
        dispatch.wake.notify_all();
        if self.on_dispatcher_thread() {
            return false;
        }
        let queue = match self.config.shutdown_timeout {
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
            return false;
        }
        drop(queue);
        self.worker
            .take()
            .is_none_or(|worker| worker.join().is_ok())
    }
}

impl Drop for AsyncAppender {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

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
        let mut appender = AsyncAppender::start(
            "test",
            AsyncAppenderConfig {
                buffer_size: 1,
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
}

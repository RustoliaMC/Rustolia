use std::{fmt, time::Duration};

/// Java char predicates operate on UTF-16 code units, including surrogates.
pub trait CharPredicate: Fn(u16) -> bool + Sized {
    fn and<P: CharPredicate>(self, other: P) -> impl CharPredicate {
        move |value| self(value) && other(value)
    }
    fn or<P: CharPredicate>(self, other: P) -> impl CharPredicate {
        move |value| self(value) || other(value)
    }
    fn negate(self) -> impl CharPredicate {
        move |value| !self(value)
    }
}
impl<F: Fn(u16) -> bool> CharPredicate for F {}

pub struct Optionull;
impl Optionull {
    pub fn or_else<T>(value: Option<T>, default: T) -> T {
        value.unwrap_or(default)
    }
    pub fn map<T, U>(value: Option<T>, map: impl FnOnce(T) -> U) -> Option<U> {
        value.map(map)
    }
    pub fn map_or_default<T, U>(value: Option<T>, map: impl FnOnce(T) -> U, default: U) -> U {
        value.map_or(default, map)
    }
    pub fn map_or_else<T, U>(
        value: Option<T>,
        map: impl FnOnce(T) -> U,
        fallback: impl FnOnce() -> U,
    ) -> U {
        value.map_or_else(fallback, map)
    }
    pub fn first<T>(iter: impl IntoIterator<Item = T>) -> Option<T> {
        iter.into_iter().next()
    }
    pub fn first_or_default<T>(iter: impl IntoIterator<Item = T>, default: T) -> T {
        Self::first(iter).unwrap_or(default)
    }
    pub fn first_or_else<T>(iter: impl IntoIterator<Item = T>, fallback: impl FnOnce() -> T) -> T {
        Self::first(iter).unwrap_or_else(fallback)
    }
    pub fn is_null_or_empty<T>(slice: Option<&[T]>) -> bool {
        slice.is_none_or(<[T]>::is_empty)
    }
}
pub struct ExitCodes;
impl ExitCodes {
    pub const CRASH_DEFAULT: i32 = -1;
    pub const CRASH_WITHOUT_REPORT: i32 = -2;
    pub const CRASH_EARLY_NO_MODULES: i32 = -3;
    pub const CRASH_EARLY_ARGUMENT_LIBRARY_LOAD: i32 = -4;
    pub const CRASH_EARLY_ARGUMENT_PARSE: i32 = -5;
    pub const CRASH_SHUTDOWN: i32 = -6;
    pub const VERSION_PARSING_FAIL: i32 = -7;
    pub const CLIENT_WATCHDOG: i32 = -8;
}
#[derive(Debug)]
pub struct IdentifierException {
    message: String,
    cause: Option<Box<dyn std::error::Error + Send + Sync>>,
}
impl IdentifierException {
    pub fn new(message: &str) -> Self {
        Self::with_optional_cause(message, None)
    }
    pub fn with_cause(
        message: &str,
        cause: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self::with_optional_cause(message, Some(Box::new(cause)))
    }
    fn with_optional_cause(
        message: &str,
        cause: Option<Box<dyn std::error::Error + Send + Sync>>,
    ) -> Self {
        let mut escaped = String::new();
        for unit in message.encode_utf16() {
            match unit {
                8 => escaped.push_str("\\b"),
                9 => escaped.push_str("\\t"),
                10 => escaped.push_str("\\n"),
                12 => escaped.push_str("\\f"),
                13 => escaped.push_str("\\r"),
                34 => escaped.push_str("\\\""),
                92 => escaped.push_str("\\\\"),
                32..=127 => escaped.push(char::from(unit as u8)),
                _ => escaped.push_str(&format!("\\u{unit:04X}")),
            }
        }
        Self {
            message: escaped,
            cause,
        }
    }
}
impl fmt::Display for IdentifierException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.message.fmt(f)
    }
}
impl std::error::Error for IdentifierException {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause
            .as_deref()
            .map(|error| error as &dyn std::error::Error)
    }
}

/// Rust lint attributes carry suppression reasons at the point of use.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SuppressForbidden {
    pub reason: &'static str,
}

pub type Task = Box<dyn FnOnce() + Send + 'static>;
pub trait ExecutorService {
    type Error;
    fn execute(&self, task: Task) -> Result<(), Self::Error>;
    /// A service that supports scoped worker names can restore the prior name
    /// after running the task, including on unwind.
    fn execute_named(&self, _name: &str, task: Task) -> Result<(), Self::Error> {
        self.execute(task)
    }
    fn shutdown(&self);
    fn await_termination(&self, timeout: Duration) -> bool;
    fn shutdown_now(&self);
}
pub trait TraceSink: Clone + Send + Sync + 'static {
    type Zone;
    fn available(&self) -> bool;
    fn begin_zone(&self, name: &str, running_in_ide: bool) -> Self::Zone;
}
pub struct TracingExecutor<S, T> {
    pub service: S,
    pub tracer: T,
    pub running_in_ide: bool,
}
impl<S: ExecutorService, T: TraceSink> TracingExecutor<S, T> {
    pub fn execute(&self, command: Task) -> Result<(), S::Error> {
        self.submit("task".into(), false, command)
    }
    pub fn for_name<'a>(
        &'a self,
        name: impl Into<String>,
    ) -> impl Fn(Task) -> Result<(), S::Error> + 'a {
        let name = name.into();
        move |command| self.submit(name.clone(), self.running_in_ide, command)
    }
    fn submit(&self, name: String, named_in_ide: bool, command: Task) -> Result<(), S::Error> {
        if !named_in_ide && !self.tracer.available() {
            return self.service.execute(command);
        }
        let tracer = self.tracer.clone();
        let ide = self.running_in_ide;
        let trace_name = name.clone();
        let traced = Box::new(move || {
            let _zone = tracer.begin_zone(&trace_name, ide);
            command();
        });
        if named_in_ide {
            self.service.execute_named(&name, traced)
        } else {
            self.service.execute(traced)
        }
    }
    pub fn shutdown_and_await(&self, timeout: Duration) {
        self.service.shutdown();
        if !self.service.await_termination(timeout) {
            self.service.shutdown_now();
        }
    }
}

pub trait ExceptionLog {
    fn error(&self, message: &str, error: &dyn std::error::Error);
}
pub struct DefaultUncaughtExceptionHandler<L>(pub L);
impl<L: ExceptionLog> DefaultUncaughtExceptionHandler<L> {
    pub fn uncaught_exception(&self, _thread: &str, error: &dyn std::error::Error) {
        self.0
            .error("Caught previously unhandled exception :", error);
    }
}
pub struct DefaultUncaughtExceptionHandlerWithName<L>(pub L);
impl<L: ExceptionLog> DefaultUncaughtExceptionHandlerWithName<L> {
    pub fn uncaught_exception(&self, thread: &str, error: &dyn std::error::Error) {
        self.0.error(
            &format!("Caught previously unhandled exception in {thread}"),
            error,
        );
    }
}

//! Server exception payloads with an optional underlying Rust error.

use std::{error::Error, fmt};

#[derive(Debug)]
pub struct ServerException<K = ()> {
    message: String,
    source: Option<Box<dyn Error + Send + Sync>>,
    pub context: K,
}

impl<K> ServerException<K> {
    pub fn new(message: impl Into<String>, context: K) -> Self {
        Self {
            message: message.into(),
            source: None,
            context,
        }
    }
    pub fn with_cause(mut self, source: impl Error + Send + Sync + 'static) -> Self {
        self.source = Some(Box::new(source));
        self
    }
    pub fn from_cause(source: impl Error + Send + Sync + 'static, context: K) -> Self {
        Self::new(source.to_string(), context).with_cause(source)
    }
}

impl<K> fmt::Display for ServerException<K> {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        output.write_str(&self.message)
    }
}

impl<K: fmt::Debug> Error for ServerException<K> {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.source.as_deref().map(|source| source as &dyn Error)
    }
}

#[derive(Debug)]
pub struct CommandFailure<C, S> {
    pub command: C,
    pub sender: S,
    pub arguments: Vec<String>,
}

#[derive(Debug)]
pub struct TabCompleteFailure<C, S>(pub CommandFailure<C, S>);

#[derive(Debug)]
pub struct PluginFailure<P, C = ()> {
    pub plugin: P,
    pub context: C,
}

#[derive(Debug)]
pub struct EnableDisableFailure;

#[derive(Debug)]
pub struct EventFailure<L, E> {
    pub listener: L,
    pub event: E,
}

#[derive(Debug)]
pub struct PluginMessageFailure<P> {
    pub player: P,
    pub channel: String,
    pub data: Vec<u8>,
}

#[derive(Debug)]
pub struct SchedulerFailure<T> {
    pub task: T,
}

#[derive(Debug)]
pub struct InternalFailure;

pub type ServerCommandException<C, S> = ServerException<CommandFailure<C, S>>;
pub type ServerTabCompleteException<C, S> = ServerException<TabCompleteFailure<C, S>>;
pub type ServerPluginException<P, C = ()> = ServerException<PluginFailure<P, C>>;
pub type ServerPluginEnableDisableException<P> = ServerPluginException<P, EnableDisableFailure>;
pub type ServerEventException<P, L, E> = ServerPluginException<P, EventFailure<L, E>>;
pub type ServerPluginMessageException<P, U> = ServerPluginException<P, PluginMessageFailure<U>>;
pub type ServerSchedulerException<P, T> = ServerPluginException<P, SchedulerFailure<T>>;
pub type ServerInternalException = ServerException<InternalFailure>;

impl ServerInternalException {
    pub fn report_internal_exception(
        cause: impl Error + Send + Sync + 'static,
        report: impl FnOnce(Self),
    ) {
        report(Self::from_cause(cause, InternalFailure));
    }
}

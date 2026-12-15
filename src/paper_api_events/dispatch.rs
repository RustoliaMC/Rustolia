use std::cell::Cell;
use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, RwLock, Weak};

use super::{
    AsyncDeclaration, Cancellation, EventDescriptor, EventExecutor, EventForm, EventKind, Payload,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Priority {
    Lowest,
    Low,
    Normal,
    High,
    Highest,
    /// Observe the final event state. Paper asks monitor listeners to avoid edits.
    Monitor,
}

/// The caller supplies Bukkit's thread classification for the current call.
/// Both the global tick thread and region tick threads are primary in Canvas.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DispatchThread {
    Tick,
    Other,
    OtherDuringShutdown,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum EventResult {
    Deny,
    #[default]
    Default,
    Allow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EventError {
    AbstractEvent,
    NoHandlerList,
    AsyncFlagRequired,
    UnexpectedAsyncFlag,
    AsyncOnTickThread,
    SyncOffTickThread,
    NotCancellable,
    NoInventoryResult,
}

#[derive(Debug)]
pub struct EventContext {
    kind: EventKind,
    asynchronous: bool,
    cancelled: Cell<bool>,
    inventory_result: Cell<EventResult>,
}

impl EventContext {
    pub fn descriptor(&self) -> &'static EventDescriptor {
        self.kind.descriptor()
    }

    pub fn is_asynchronous(&self) -> bool {
        self.asynchronous
    }

    pub fn is_cancelled(&self) -> bool {
        match self.descriptor().cancellation {
            Cancellation::None => false,
            Cancellation::Flag => self.cancelled.get(),
            Cancellation::Result => self.inventory_result.get() == EventResult::Deny,
        }
    }

    pub fn set_cancelled(&self, cancelled: bool) -> Result<(), EventError> {
        match self.descriptor().cancellation {
            Cancellation::None => return Err(EventError::NotCancellable),
            Cancellation::Flag => self.cancelled.set(cancelled),
            Cancellation::Result => {
                self.inventory_result.set(if cancelled {
                    EventResult::Deny
                } else {
                    EventResult::Allow
                });
            }
        }
        Ok(())
    }

    pub fn inventory_result(&self) -> Option<EventResult> {
        (self.descriptor().cancellation == Cancellation::Result)
            .then_some(self.inventory_result.get())
    }

    pub fn set_inventory_result(&self, result: EventResult) -> Result<(), EventError> {
        if self.descriptor().cancellation != Cancellation::Result {
            return Err(EventError::NoInventoryResult);
        }
        self.inventory_result.set(result);
        Ok(())
    }
}

#[derive(Debug)]
pub struct Event<P: Payload> {
    context: EventContext,
    payload: P,
}

impl<P: Payload> Event<P> {
    /// Creates an event on the given origin thread, resolving off-primary flags.
    pub fn new(payload: P, origin: DispatchThread) -> Result<Self, EventError> {
        let asynchronous = match P::KIND.descriptor().async_declaration {
            AsyncDeclaration::Synchronous => false,
            AsyncDeclaration::Asynchronous => true,
            AsyncDeclaration::OffPrimaryThread => origin != DispatchThread::Tick,
            AsyncDeclaration::Explicit => return Err(EventError::AsyncFlagRequired),
        };
        Self::build(payload, asynchronous)
    }

    pub fn with_async_flag(payload: P, asynchronous: bool) -> Result<Self, EventError> {
        if P::KIND.descriptor().async_declaration != AsyncDeclaration::Explicit {
            return Err(EventError::UnexpectedAsyncFlag);
        }
        Self::build(payload, asynchronous)
    }

    fn build(payload: P, asynchronous: bool) -> Result<Self, EventError> {
        if P::KIND.descriptor().form == EventForm::Abstract {
            return Err(EventError::AbstractEvent);
        }
        Ok(Self {
            context: EventContext {
                kind: P::KIND,
                asynchronous,
                cancelled: Cell::new(false),
                inventory_result: Cell::new(EventResult::Default),
            },
            payload,
        })
    }

    pub fn context(&self) -> &EventContext {
        &self.context
    }

    pub fn payload(&self) -> &P {
        &self.payload
    }

    pub fn into_payload(self) -> P {
        self.payload
    }
}

struct Listener {
    priority: Priority,
    ignore_cancelled: bool,
    executor: EventExecutor,
}

#[derive(Clone)]
pub struct Registration {
    owner: &'static str,
    listener: Weak<Listener>,
}

#[derive(Default)]
struct HandlerList {
    listeners: RwLock<Arc<[Arc<Listener>]>>,
}

impl HandlerList {
    fn snapshot(&self) -> Arc<[Arc<Listener>]> {
        self.listeners
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    fn update<T>(&self, change: impl FnOnce(&mut Vec<Arc<Listener>>) -> T) -> T {
        let mut list = self
            .listeners
            .write()
            .unwrap_or_else(|error| error.into_inner());
        let mut updated = list.to_vec();
        let result = change(&mut updated);
        let old = std::mem::replace(&mut *list, updated.into());
        drop(list);
        // Callback captures can run user-defined destructors.
        drop(old);
        result
    }
}

/// Priority-ordered listener lists shared by events with the same Java owner.
pub struct EventBus {
    lists: BTreeMap<&'static str, HandlerList>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DispatchReport {
    /// Includes listeners that panicked.
    pub invoked: usize,
    pub skipped_cancelled: usize,
    pub panicked: usize,
    pub allowed: bool,
}

impl Default for EventBus {
    fn default() -> Self {
        let lists = EventKind::ALL
            .iter()
            .filter_map(|kind| kind.descriptor().handler_list);
        Self {
            lists: lists.map(|owner| (owner, HandlerList::default())).collect(),
        }
    }
}

impl EventBus {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register<P: Payload>(
        &self,
        priority: Priority,
        ignore_cancelled: bool,
        callback: impl Fn(&EventContext, &P) + Send + Sync + 'static,
    ) -> Result<Registration, EventError> {
        self.register_executor(priority, ignore_cancelled, EventExecutor::new(callback))
    }

    pub fn register_executor(
        &self,
        priority: Priority,
        ignore_cancelled: bool,
        executor: EventExecutor,
    ) -> Result<Registration, EventError> {
        let (owner, list) = self.handlers(executor.kind)?;
        let listener = Arc::new(Listener {
            priority,
            ignore_cancelled,
            executor,
        });
        let registration = Registration {
            owner,
            listener: Arc::downgrade(&listener),
        };
        list.update(|listeners| {
            let index = listeners.partition_point(|current| current.priority <= priority);
            listeners.insert(index, listener);
        });
        Ok(registration)
    }

    pub fn unregister(&self, registration: &Registration) -> bool {
        let Some(listener) = registration.listener.upgrade() else {
            return false;
        };
        self.lists.get(registration.owner).is_some_and(|list| {
            list.update(|listeners| {
                let before = listeners.len();
                listeners.retain(|entry| !Arc::ptr_eq(entry, &listener));
                listeners.len() != before
            })
        })
    }

    pub fn listener_count(&self, kind: EventKind) -> Option<usize> {
        self.handlers(kind)
            .ok()
            .map(|(_, list)| list.snapshot().len())
    }

    pub fn dispatch<P: Payload>(
        &self,
        event: &Event<P>,
        thread: DispatchThread,
    ) -> Result<DispatchReport, EventError> {
        let (_, list) = self.handlers(P::KIND)?;
        let listeners = list.snapshot();
        // Canvas skips the thread checks when the handler list is empty.
        if listeners.is_empty() {
            return Ok(DispatchReport {
                allowed: !event.context.is_cancelled(),
                ..DispatchReport::default()
            });
        }

        match (event.context.is_asynchronous(), thread) {
            (true, DispatchThread::Tick) => return Err(EventError::AsyncOnTickThread),
            (false, DispatchThread::Other) => return Err(EventError::SyncOffTickThread),
            _ => {}
        }
        let descriptor = P::KIND.descriptor();
        let mut report = DispatchReport::default();
        for listener in listeners.iter() {
            let listener_kind = listener.executor.kind;
            if listener_kind != P::KIND
                && !descriptor
                    .superclasses
                    .contains(&listener_kind.descriptor().java_class)
            {
                continue;
            }
            if listener.ignore_cancelled && event.context.is_cancelled() {
                report.skipped_cancelled += 1;
                continue;
            }
            match catch_unwind(AssertUnwindSafe(|| {
                (listener.executor.callback)(&event.context, &event.payload)
            })) {
                Ok(true) => report.invoked += 1,
                Ok(false) => {}
                Err(_) => {
                    report.invoked += 1;
                    report.panicked += 1;
                }
            }
        }
        report.allowed = !event.context.is_cancelled();
        Ok(report)
    }

    fn handlers(&self, kind: EventKind) -> Result<(&'static str, &HandlerList), EventError> {
        let owner = kind
            .descriptor()
            .handler_list
            .ok_or(EventError::NoHandlerList)?;
        self.lists
            .get(owner)
            .map(|list| (owner, list))
            .ok_or(EventError::NoHandlerList)
    }
}

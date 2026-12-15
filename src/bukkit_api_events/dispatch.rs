use std::any::Any;
use std::collections::BTreeMap;
use std::fmt;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard};

use super::{Event, EventKind, EventPayload, Handle, PayloadError};

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum EventPriority {
    Lowest = 0,
    Low = 1,
    #[default]
    Normal = 2,
    High = 3,
    Highest = 4,
    Monitor = 5,
}

impl EventPriority {
    pub const ALL: [Self; 6] = [
        Self::Lowest,
        Self::Low,
        Self::Normal,
        Self::High,
        Self::Highest,
        Self::Monitor,
    ];

    pub const fn slot(self) -> usize {
        self as usize
    }

    pub const fn java_name(self) -> &'static str {
        match self {
            Self::Lowest => "LOWEST",
            Self::Low => "LOW",
            Self::Normal => "NORMAL",
            Self::High => "HIGH",
            Self::Highest => "HIGHEST",
            Self::Monitor => "MONITOR",
        }
    }
}

/// Registration options corresponding to Bukkit's event handler annotation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EventHandler {
    pub priority: EventPriority,
    pub ignore_cancelled: bool,
}

/// Plugin-owned listener identity shared by its individual registrations.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Listener(pub Handle);

#[derive(Debug)]
pub struct EventException {
    message: String,
    cause: Option<Box<dyn std::error::Error + Send + Sync>>,
}

impl EventException {
    pub fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            cause: None,
        }
    }

    pub fn with_cause(
        message: impl Into<String>,
        cause: impl std::error::Error + Send + Sync + 'static,
    ) -> Self {
        Self {
            message: message.into(),
            cause: Some(Box::new(cause)),
        }
    }

    fn from_panic(payload: Box<dyn Any + Send>) -> Self {
        // Dropping a custom panic value can itself unwind.
        match catch_unwind(AssertUnwindSafe(move || {
            payload
                .downcast_ref::<String>()
                .cloned()
                .or_else(|| payload.downcast_ref::<&str>().map(|s| (*s).to_owned()))
        })) {
            Ok(message) => Self::new(message.unwrap_or_else(|| "listener panicked".into())),
            Err(nested) => {
                std::mem::forget(nested);
                Self::new("listener panic payload panicked during drop")
            }
        }
    }
}

impl fmt::Display for EventException {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EventException {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        self.cause.as_deref().map(|cause| cause as _)
    }
}

impl From<PayloadError> for EventException {
    fn from(error: PayloadError) -> Self {
        Self::with_cause(error.to_string(), error)
    }
}

type Executor = dyn Fn(&mut dyn Event) -> Result<bool, EventException> + Send + Sync;

pub struct RegisteredListener {
    listener: Listener,
    plugin: Handle,
    options: EventHandler,
    target: Option<EventKind>,
    execute: Box<Executor>,
}

impl RegisteredListener {
    pub fn new(
        listener: Listener,
        plugin: Handle,
        options: EventHandler,
        execute: impl Fn(&mut dyn Event) -> Result<(), EventException> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            listener,
            plugin,
            options,
            target: None,
            execute: Box::new(move |event| execute(event).map(|()| true)),
        })
    }

    /// Register for a payload type. A child on the same handler list can
    /// supply its embedded parent payload to this listener.
    pub fn typed<E: EventPayload>(
        listener: Listener,
        plugin: Handle,
        options: EventHandler,
        execute: impl Fn(&mut E) -> Result<(), EventException> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Self::typed_with_event_kind(listener, plugin, options, move |event, _| execute(event))
    }

    /// Also supply the concrete Java event kind when projecting a child as
    /// its parent payload.
    pub fn typed_with_event_kind<E: EventPayload>(
        listener: Listener,
        plugin: Handle,
        options: EventHandler,
        execute: impl Fn(&mut E, EventKind) -> Result<(), EventException> + Send + Sync + 'static,
    ) -> Arc<Self> {
        Arc::new(Self {
            listener,
            plugin,
            options,
            target: Some(E::KIND),
            execute: Box::new(move |event| {
                let kind = event.kind();
                match event
                    .project_mut(E::KIND)
                    .and_then(|value| value.downcast_mut::<E>())
                {
                    Some(value) => execute(value, kind).map(|()| true),
                    None => Ok(false),
                }
            }),
        })
    }

    pub fn listener(&self) -> Listener {
        self.listener
    }
    pub fn plugin(&self) -> Handle {
        self.plugin
    }
    pub fn priority(&self) -> EventPriority {
        self.options.priority
    }
    pub fn is_ignoring_cancelled(&self) -> bool {
        self.options.ignore_cancelled
    }

    /// Returns whether this registration's executor ran.
    pub fn call_event(&self, event: &mut dyn Event) -> Result<bool, EventException> {
        catch_unwind(AssertUnwindSafe(|| {
            if self.is_ignoring_cancelled() && event.is_cancelled() {
                return Ok(false);
            }
            (self.execute)(event)
        }))
        .unwrap_or_else(|panic| Err(EventException::from_panic(panic)))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegisterError {
    AlreadyRegistered,
    NoHandlerList,
    WrongHandlerList,
}

type Registration = Arc<RegisteredListener>;

#[derive(Default)]
struct HandlerState {
    slots: [Vec<Registration>; 6],
    baked: Option<Arc<[Registration]>>,
}

/// A stable snapshot is taken before dispatch begins. Edits made by a callback
/// are visible to later dispatches, including nested calls.
#[derive(Default)]
pub struct HandlerList {
    state: Mutex<HandlerState>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl HandlerList {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, registration: Registration) -> Result<(), RegisterError> {
        let mut state = lock(&self.state);
        let slot = &mut state.slots[registration.priority().slot()];
        if slot
            .iter()
            .any(|existing| Arc::ptr_eq(existing, &registration))
        {
            return Err(RegisterError::AlreadyRegistered);
        }
        slot.push(registration);
        state.baked = None;
        Ok(())
    }

    pub fn register_all(
        &self,
        registrations: impl IntoIterator<Item = Registration>,
    ) -> Result<(), RegisterError> {
        for registration in registrations {
            self.register(registration)?;
        }
        Ok(())
    }

    pub fn unregister(&self, registration: &Registration) -> bool {
        self.remove(|candidate| Arc::ptr_eq(candidate, registration)) != 0
    }

    pub fn unregister_plugin(&self, plugin: Handle) -> usize {
        self.remove(|candidate| candidate.plugin == plugin)
    }

    pub fn unregister_listener(&self, listener: Listener) -> usize {
        self.remove(|candidate| candidate.listener == listener)
    }

    pub fn clear(&self) -> usize {
        self.remove(|_| true)
    }

    fn remove(&self, matches: impl Fn(&Registration) -> bool) -> usize {
        // Release removed callbacks outside the lock. Their captures may have
        // destructors that re-enter the list.
        let removed = {
            let mut state = lock(&self.state);
            let mut removed = Vec::new();
            for slot in &mut state.slots {
                slot.retain(|registration| {
                    if matches(registration) {
                        removed.push(Arc::clone(registration));
                        false
                    } else {
                        true
                    }
                });
            }
            if !removed.is_empty() {
                state.baked = None;
            }
            removed
        };
        removed.len()
    }

    pub fn bake(&self) -> Arc<[Registration]> {
        let mut state = lock(&self.state);
        if let Some(baked) = &state.baked {
            return Arc::clone(baked);
        }
        let baked: Arc<[Registration]> = state.slots.iter().flatten().cloned().collect();
        state.baked = Some(Arc::clone(&baked));
        baked
    }

    pub fn registered_listeners(&self) -> Arc<[Registration]> {
        self.bake()
    }

    pub fn has_listeners(&self) -> bool {
        !self.bake().is_empty()
    }

    pub fn dispatch(&self, event: &mut dyn Event) -> DispatchReport {
        self.dispatch_enabled(event, |_| true)
    }

    pub fn dispatch_enabled(
        &self,
        event: &mut dyn Event,
        enabled: impl Fn(Handle) -> bool,
    ) -> DispatchReport {
        Self::dispatch_snapshot(&self.bake(), event, enabled)
    }

    fn dispatch_snapshot(
        registrations: &[Registration],
        event: &mut dyn Event,
        enabled: impl Fn(Handle) -> bool,
    ) -> DispatchReport {
        let mut report = DispatchReport::default();
        for registration in registrations {
            let result = catch_unwind(AssertUnwindSafe(|| {
                if enabled(registration.plugin()) {
                    registration.call_event(event)
                } else {
                    Ok(false)
                }
            }))
            .unwrap_or_else(|panic| Err(EventException::from_panic(panic)));
            match result {
                Ok(true) => report.invoked += 1,
                Ok(false) => report.skipped += 1,
                Err(error) => report.failures.push(ListenerFailure {
                    plugin: registration.plugin(),
                    listener: registration.listener(),
                    error,
                }),
            }
        }
        report.cancelled = event.is_cancelled();
        report
    }
}

#[derive(Debug)]
pub struct ListenerFailure {
    pub plugin: Handle,
    pub listener: Listener,
    pub error: EventException,
}

#[derive(Debug, Default)]
pub struct DispatchReport {
    pub invoked: usize,
    pub skipped: usize,
    pub failures: Vec<ListenerFailure>,
    pub cancelled: bool,
}

impl DispatchReport {
    pub fn is_allowed(&self) -> bool {
        !self.cancelled
    }
}

/// Canvas treats both region and global tick threads as primary threads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DispatchThread {
    Tick,
    Other,
    OtherDuringShutdown,
}

impl DispatchThread {
    pub fn is_primary(self) -> bool {
        self == Self::Tick
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum DispatchError {
    AbstractEvent,
    NoHandlerList,
    AsynchronousOnTickThread,
    SynchronousOffTickThread,
}

/// Owns all handler lists for one server or independent dispatcher.
#[derive(Default)]
pub struct HandlerRegistry {
    lists: Mutex<BTreeMap<EventKind, Arc<HandlerList>>>,
}

impl HandlerRegistry {
    pub fn handler_list(&self, kind: EventKind) -> Option<Arc<HandlerList>> {
        let owner = kind.descriptor().handler_owner?;
        Some(self.list_for_owner(owner))
    }

    fn list_for_owner(&self, owner: EventKind) -> Arc<HandlerList> {
        Arc::clone(lock(&self.lists).entry(owner).or_default())
    }

    pub fn register(
        &self,
        kind: EventKind,
        registration: Registration,
    ) -> Result<(), RegisterError> {
        let owner = kind
            .descriptor()
            .handler_owner
            .ok_or(RegisterError::NoHandlerList)?;
        if registration
            .target
            .is_some_and(|target| target.descriptor().handler_owner != Some(owner))
        {
            return Err(RegisterError::WrongHandlerList);
        }
        self.list_for_owner(owner).register(registration)
    }

    pub fn handler_lists(&self) -> Vec<(EventKind, Arc<HandlerList>)> {
        lock(&self.lists)
            .iter()
            .map(|(&kind, list)| (kind, Arc::clone(list)))
            .collect()
    }

    pub fn bake_all(&self) {
        for (_, list) in self.handler_lists() {
            list.bake();
        }
    }

    pub fn unregister_all(&self) -> usize {
        self.handler_lists()
            .iter()
            .map(|(_, list)| list.clear())
            .sum()
    }

    pub fn unregister_plugin(&self, plugin: Handle) -> usize {
        self.handler_lists()
            .iter()
            .map(|(_, list)| list.unregister_plugin(plugin))
            .sum()
    }

    pub fn unregister_listener(&self, listener: Listener) -> usize {
        self.handler_lists()
            .iter()
            .map(|(_, list)| list.unregister_listener(listener))
            .sum()
    }

    pub fn registered_listeners(&self, plugin: Handle) -> Vec<Registration> {
        self.handler_lists()
            .iter()
            .flat_map(|(_, list)| {
                list.bake()
                    .iter()
                    .filter(|registration| registration.plugin == plugin)
                    .cloned()
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    pub fn dispatch(
        &self,
        event: &mut dyn Event,
        thread: DispatchThread,
    ) -> Result<DispatchReport, DispatchError> {
        self.dispatch_enabled(event, thread, |_| true)
    }

    pub fn dispatch_enabled(
        &self,
        event: &mut dyn Event,
        thread: DispatchThread,
        enabled: impl Fn(Handle) -> bool,
    ) -> Result<DispatchReport, DispatchError> {
        let kind = event.kind();
        if kind.descriptor().abstract_event {
            return Err(DispatchError::AbstractEvent);
        }
        let list = self
            .handler_list(kind)
            .ok_or(DispatchError::NoHandlerList)?;
        let registrations = list.bake();
        // Canvas returns before checking thread eligibility when no listeners exist.
        if registrations.is_empty() {
            return Ok(DispatchReport {
                cancelled: event.is_cancelled(),
                ..DispatchReport::default()
            });
        }
        match (event.is_asynchronous(), thread) {
            (true, DispatchThread::Tick) => return Err(DispatchError::AsynchronousOnTickThread),
            (false, DispatchThread::Other) => return Err(DispatchError::SynchronousOffTickThread),
            _ => {}
        }
        Ok(HandlerList::dispatch_snapshot(
            &registrations,
            event,
            enabled,
        ))
    }
}

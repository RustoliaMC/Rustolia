//! Lifecycle registrar events and Bukkit listener dispatch policy.

use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet},
};

use super::host::{HandlerHandle, PluginHandle, ProviderId};

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum OwnerKind {
    Bootstrap,
    Plugin,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct EventOwner {
    pub provider: ProviderId,
    pub kind: OwnerKind,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OwnerFilter {
    Bootstrap,
    Plugin,
    Either,
}

impl OwnerFilter {
    fn allows(self, owner: EventOwner) -> bool {
        matches!(
            (self, owner.kind),
            (Self::Either, _)
                | (Self::Bootstrap, OwnerKind::Bootstrap)
                | (Self::Plugin, OwnerKind::Plugin)
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HandlerOrder {
    Priority(Option<i32>),
    Monitor(bool),
}

impl HandlerOrder {
    pub const DEFAULT_PRIORITY: Self = Self::Priority(Some(0));
    pub const PRIORITY_MONITOR: Self = Self::Priority(None);
    pub const DEFAULT_MONITORABLE: Self = Self::Monitor(false);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventOrder {
    Prioritized,
    Monitorable,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct EventTypeId(usize);

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LifecycleEventType {
    pub name: String,
    pub owners: OwnerFilter,
    pub order: EventOrder,
    pub bootstrap_blocks_reload: bool,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum TagPhase {
    PreFlatten,
    PostFlatten,
}

impl LifecycleEventType {
    fn tag(phase: TagPhase) -> Self {
        let stage = match phase {
            TagPhase::PreFlatten => "pre-flatten",
            TagPhase::PostFlatten => "post-flatten",
        };
        Self {
            name: stage.to_owned(),
            owners: OwnerFilter::Bootstrap,
            order: EventOrder::Prioritized,
            bootstrap_blocks_reload: true,
        }
    }
}

pub trait LifecycleEvent {
    fn set_owner(&mut self, owner: Option<EventOwner>);
    fn invalidate(&mut self);
}

pub trait Registrar {
    fn set_current_owner(&mut self, owner: Option<EventOwner>);
    fn invalidate(&mut self) {}
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReloadCause {
    Initial,
    Reload,
}

pub struct RegistrarEvent<R> {
    pub registrar: R,
    pub cause: Option<ReloadCause>,
}

impl<R: Registrar> LifecycleEvent for RegistrarEvent<R> {
    fn set_owner(&mut self, owner: Option<EventOwner>) {
        self.registrar.set_current_owner(owner);
    }

    fn invalidate(&mut self) {
        self.registrar.invalidate();
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LifecycleError {
    DispatchInProgress,
    UnknownType,
    WrongOwner,
    WrongOrder,
    RegistrationClosed,
    Handler {
        event: String,
        owner: EventOwner,
        message: String,
    },
}

impl std::fmt::Display for LifecycleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DispatchInProgress => write!(f, "lifecycle dispatch is already in progress"),
            Self::UnknownType => write!(f, "unknown lifecycle event type"),
            Self::WrongOwner => write!(f, "lifecycle event does not support this owner"),
            Self::WrongOrder => write!(f, "invalid handler configuration for lifecycle event"),
            Self::RegistrationClosed => write!(f, "lifecycle registration is closed"),
            Self::Handler {
                event,
                owner,
                message,
            } => {
                write!(
                    f,
                    "lifecycle event {event} failed for provider {}: {message}",
                    owner.provider.0
                )
            }
        }
    }
}

impl std::error::Error for LifecycleError {}

#[derive(Clone, Copy)]
struct Registration {
    owner: EventOwner,
    handler: HandlerHandle,
    order: HandlerOrder,
}

struct EventType {
    spec: LifecycleEventType,
    handlers: Vec<Registration>,
}

#[derive(Default)]
pub struct LifecycleEventManager {
    types: RefCell<Vec<EventType>>,
    tags: RefCell<HashMap<(String, TagPhase), EventTypeId>>,
    open: RefCell<HashSet<EventOwner>>,
    firing: Cell<bool>,
    blocks_reload: Cell<bool>,
}

struct DispatchGuard<'a>(&'a Cell<bool>);

impl Drop for DispatchGuard<'_> {
    fn drop(&mut self) {
        self.0.set(false);
    }
}

impl LifecycleEventManager {
    fn check_mutation(&self) -> Result<(), LifecycleError> {
        if self.firing.get() {
            return Err(LifecycleError::DispatchInProgress);
        }
        Ok(())
    }

    pub fn define(&self, spec: LifecycleEventType) -> Result<EventTypeId, LifecycleError> {
        self.check_mutation()?;
        let mut types = self.types.borrow_mut();
        let id = EventTypeId(types.len());
        types.push(EventType {
            spec,
            handlers: Vec::new(),
        });
        Ok(id)
    }

    pub fn tag_type(&self, registry: &str, phase: TagPhase) -> Result<EventTypeId, LifecycleError> {
        let key = (registry.to_owned(), phase);
        if let Some(id) = self.tags.borrow().get(&key).copied() {
            return Ok(id);
        }
        let id = self.define(LifecycleEventType::tag(phase))?;
        self.tags.borrow_mut().insert(key, id);
        Ok(id)
    }

    pub(crate) fn open(&self, owner: EventOwner) -> Result<(), LifecycleError> {
        self.check_mutation()?;
        self.open.borrow_mut().insert(owner);
        Ok(())
    }

    pub(crate) fn lock(&self, owner: EventOwner) -> Result<(), LifecycleError> {
        self.check_mutation()?;
        self.open.borrow_mut().remove(&owner);
        Ok(())
    }

    pub fn register(
        &self,
        event: EventTypeId,
        owner: EventOwner,
        handler: HandlerHandle,
        order: HandlerOrder,
    ) -> Result<(), LifecycleError> {
        self.check_mutation()?;
        if !self.open.borrow().contains(&owner) {
            return Err(LifecycleError::RegistrationClosed);
        }
        let mut types = self.types.borrow_mut();
        let event = types.get_mut(event.0).ok_or(LifecycleError::UnknownType)?;
        if !event.spec.owners.allows(owner) {
            return Err(LifecycleError::WrongOwner);
        }
        if !matches!(
            (event.spec.order, order),
            (EventOrder::Prioritized, HandlerOrder::Priority(_))
                | (EventOrder::Monitorable, HandlerOrder::Monitor(_))
        ) {
            return Err(LifecycleError::WrongOrder);
        }
        if event.spec.bootstrap_blocks_reload && owner.kind == OwnerKind::Bootstrap {
            self.blocks_reload.set(true);
        }
        event.handlers.push(Registration {
            owner,
            handler,
            order,
        });
        event.handlers.sort_by_key(|handler| match handler.order {
            HandlerOrder::Priority(priority) => (priority.is_none(), priority.unwrap_or_default()),
            HandlerOrder::Monitor(monitor) => (monitor, 0),
        });
        Ok(())
    }

    pub fn unregister(&self, provider: ProviderId) -> Result<(), LifecycleError> {
        self.check_mutation()?;
        for event in self.types.borrow_mut().iter_mut() {
            event
                .handlers
                .retain(|handler| handler.owner.provider != provider);
        }
        self.open
            .borrow_mut()
            .retain(|owner| owner.provider != provider);
        Ok(())
    }

    pub fn blocks_reloading(&self) -> bool {
        self.blocks_reload.get()
    }

    pub fn has_handlers(&self, event: EventTypeId) -> bool {
        self.types
            .borrow()
            .get(event.0)
            .is_some_and(|event| !event.handlers.is_empty())
    }

    pub fn fire<E: LifecycleEvent>(
        &self,
        id: EventTypeId,
        event: &mut E,
        mut filter: impl FnMut(EventOwner) -> bool,
        mut invoke: impl FnMut(HandlerHandle, &mut E) -> Result<(), String>,
    ) -> Result<(), LifecycleError> {
        self.check_mutation()?;
        let (name, handlers) = {
            let types = self.types.borrow();
            let entry = types.get(id.0).ok_or(LifecycleError::UnknownType)?;
            (entry.spec.name.clone(), entry.handlers.clone())
        };
        self.firing.set(true);
        let _dispatch = DispatchGuard(&self.firing);
        for handler in handlers.into_iter().filter(|handler| filter(handler.owner)) {
            event.set_owner(Some(handler.owner));
            let result = invoke(handler.handler, event);
            event.set_owner(None);
            if let Err(message) = result {
                return Err(LifecycleError::Handler {
                    event: name,
                    owner: handler.owner,
                    message,
                });
            }
        }
        event.invalidate();
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum EventPriority {
    Lowest,
    Low,
    Normal,
    High,
    Highest,
    Monitor,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Listener {
    pub plugin: PluginHandle,
    pub handler: HandlerHandle,
    pub priority: EventPriority,
    pub ignore_cancelled: bool,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum EventDispatchError {
    PluginDisabled,
    WrongThread,
}

#[derive(Default)]
pub struct ServerEventManager {
    listeners: HashMap<String, Vec<Listener>>,
}

pub trait ServerEvent {
    fn handler_list(&self) -> &str;
    fn asynchronous(&self) -> bool;
    fn cancelled(&self) -> bool;
}

pub trait ListenerHost<E> {
    fn enabled(&self, plugin: PluginHandle) -> bool;
    fn invoke(&mut self, listener: Listener, event: &mut E) -> Result<(), String>;
    fn report_failure(&mut self, listener: Listener, event: &E, error: String);
}

impl ServerEventManager {
    pub fn register(
        &mut self,
        handler_list: impl Into<String>,
        listener: Listener,
        enabled: bool,
    ) -> Result<(), EventDispatchError> {
        if !enabled {
            return Err(EventDispatchError::PluginDisabled);
        }
        let entries = self.listeners.entry(handler_list.into()).or_default();
        if !entries.contains(&listener) {
            entries.push(listener);
            entries.sort_by_key(|listener| listener.priority);
        }
        Ok(())
    }

    pub fn unregister(&mut self, plugin: PluginHandle) {
        self.listeners.retain(|_, entries| {
            entries.retain(|listener| listener.plugin != plugin);
            !entries.is_empty()
        });
    }

    pub fn fire<E: ServerEvent>(
        &self,
        event: &mut E,
        primary_thread: bool,
        stopping: bool,
        host: &mut impl ListenerHost<E>,
    ) -> Result<(), EventDispatchError> {
        let Some(listeners) = self.listeners.get(event.handler_list()) else {
            return Ok(());
        };
        if (event.asynchronous() && primary_thread)
            || (!event.asynchronous() && !primary_thread && !stopping)
        {
            return Err(EventDispatchError::WrongThread);
        }
        for &listener in listeners {
            if host.enabled(listener.plugin)
                && !(listener.ignore_cancelled && event.cancelled())
                && let Err(message) = host.invoke(listener, event)
            {
                host.report_failure(listener, event, message);
            }
        }
        Ok(())
    }

    pub fn clear(&mut self) {
        self.listeners.clear();
    }
}

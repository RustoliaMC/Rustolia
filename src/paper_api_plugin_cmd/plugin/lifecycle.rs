use super::super::Key;
use super::{DatapackRegistrar, PluginMeta, PostFlattenTagRegistrar, PreFlattenTagRegistrar};
use std::any::{Any, TypeId};
use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, catch_unwind, resume_unwind};
use std::sync::Arc;

pub trait LifecycleEvent: Any {
    #[doc(hidden)]
    fn set_owner(&mut self, _owner: Option<&PluginMeta>) {}

    #[doc(hidden)]
    fn set_valid(&mut self, _valid: bool) {}
}

pub trait LifecycleEventOwner {
    fn plugin_meta(&self) -> &PluginMeta;
}

impl LifecycleEventOwner for PluginMeta {
    fn plugin_meta(&self) -> &PluginMeta {
        self
    }
}

pub trait Registrar {
    fn set_current_owner(&mut self, _owner: Option<&PluginMeta>) {}
    fn set_valid(&mut self, _valid: bool) {}
}

impl<R: Registrar + ?Sized> Registrar for Box<R> {
    fn set_current_owner(&mut self, owner: Option<&PluginMeta>) {
        (**self).set_current_owner(owner);
    }

    fn set_valid(&mut self, valid: bool) {
        (**self).set_valid(valid);
    }
}

#[derive(Clone, Debug)]
pub struct RegistrarEvent<R> {
    registrar: R,
}

impl<R: Registrar> RegistrarEvent<R> {
    pub fn new(registrar: R) -> Self {
        Self { registrar }
    }

    pub fn registrar(&mut self) -> &mut R {
        &mut self.registrar
    }

    pub fn into_registrar(self) -> R {
        self.registrar
    }
}

impl<R: Registrar + 'static> LifecycleEvent for RegistrarEvent<R> {
    fn set_owner(&mut self, owner: Option<&PluginMeta>) {
        self.registrar.set_current_owner(owner);
    }

    fn set_valid(&mut self, valid: bool) {
        self.registrar.set_valid(valid);
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cause {
    Initial,
    Reload,
}

#[derive(Clone, Debug)]
pub struct ReloadableRegistrarEvent<R> {
    inner: RegistrarEvent<R>,
    cause: Cause,
}

impl<R: Registrar> ReloadableRegistrarEvent<R> {
    pub fn new(registrar: R, cause: Cause) -> Self {
        Self {
            inner: RegistrarEvent::new(registrar),
            cause,
        }
    }

    pub fn registrar(&mut self) -> &mut R {
        self.inner.registrar()
    }

    pub fn into_registrar(self) -> R {
        self.inner.into_registrar()
    }

    pub fn cause(&self) -> Cause {
        self.cause
    }
}

impl<R: Registrar + 'static> LifecycleEvent for ReloadableRegistrarEvent<R> {
    fn set_owner(&mut self, owner: Option<&PluginMeta>) {
        self.inner.set_owner(owner);
    }
    fn set_valid(&mut self, valid: bool) {
        self.inner.set_valid(valid);
    }
}

pub trait LifecycleEventHandler<E> {
    fn run(&mut self, event: &mut E);
}

impl<E, F: FnMut(&mut E)> LifecycleEventHandler<E> for F {
    fn run(&mut self, event: &mut E) {
        self(event);
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum OwnerScope {
    Any,
    Plugin,
    Bootstrap,
}

pub enum Monitorable {}
pub enum Prioritizable {}

#[derive(Clone, Debug)]
struct ProviderEvent(Arc<()>);

impl PartialEq for ProviderEvent {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Eq for ProviderEvent {}

impl Hash for ProviderEvent {
    fn hash<H: Hasher>(&self, state: &mut H) {
        Arc::as_ptr(&self.0).hash(state);
    }
}

#[derive(Clone, Debug, Eq, Hash, PartialEq)]
struct EventKey {
    name: Cow<'static, str>,
    registry: Option<Key>,
    scope: OwnerScope,
    event: TypeId,
    mode: TypeId,
    identity: Option<ProviderEvent>,
}

pub struct LifecycleEventType<E, M = Prioritizable> {
    name: Cow<'static, str>,
    scope: OwnerScope,
    registry: Option<Key>,
    identity: Option<ProviderEvent>,
    signature: PhantomData<fn(E, M)>,
}

impl<E: LifecycleEvent, M: 'static> LifecycleEventType<E, M> {
    const fn named(name: &'static str, scope: OwnerScope) -> Self {
        Self {
            name: Cow::Borrowed(name),
            scope,
            registry: None,
            identity: None,
            signature: PhantomData,
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn owner_scope(&self) -> OwnerScope {
        self.scope
    }

    pub fn new_handler(
        &self,
        handler: impl FnMut(&mut E) + 'static,
    ) -> LifecycleEventHandlerConfiguration<E, M> {
        self.configure(handler)
    }

    pub fn configure(
        &self,
        handler: impl LifecycleEventHandler<E> + 'static,
    ) -> LifecycleEventHandlerConfiguration<E, M> {
        LifecycleEventHandlerConfiguration {
            key: self.key(),
            order: HandlerOrder::Priority(0),
            handler: Box::new(handler),
            mode: PhantomData,
        }
    }

    fn key(&self) -> EventKey {
        EventKey {
            name: self.name.clone(),
            registry: self.registry.clone(),
            scope: self.scope,
            event: TypeId::of::<E>(),
            mode: TypeId::of::<M>(),
            identity: self.identity.clone(),
        }
    }
}

pub struct LifecycleEventHandlerConfiguration<E, M> {
    key: EventKey,
    order: HandlerOrder,
    handler: Box<dyn LifecycleEventHandler<E>>,
    mode: PhantomData<fn() -> M>,
}

pub type MonitorLifecycleEventHandlerConfiguration<E> =
    LifecycleEventHandlerConfiguration<E, Monitorable>;
pub type PrioritizedLifecycleEventHandlerConfiguration<E> =
    LifecycleEventHandlerConfiguration<E, Prioritizable>;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
enum HandlerOrder {
    Priority(i32),
    Monitor,
}

impl<E, M> LifecycleEventHandlerConfiguration<E, M> {
    pub fn monitor(mut self) -> Self {
        self.order = HandlerOrder::Monitor;
        self
    }
}

impl<E> PrioritizedLifecycleEventHandlerConfiguration<E> {
    pub fn priority(mut self, priority: i32) -> Self {
        self.order = HandlerOrder::Priority(priority);
        self
    }
}

pub struct LifecycleEventTypeProvider;

impl LifecycleEventTypeProvider {
    pub fn monitor<E: LifecycleEvent>(
        name: impl Into<Cow<'static, str>>,
        scope: OwnerScope,
    ) -> LifecycleEventType<E, Monitorable> {
        LifecycleEventType {
            name: name.into(),
            scope,
            registry: None,
            identity: Some(ProviderEvent(Arc::new(()))),
            signature: PhantomData,
        }
    }

    pub fn prioritized<E: LifecycleEvent>(
        name: impl Into<Cow<'static, str>>,
        scope: OwnerScope,
    ) -> LifecycleEventType<E> {
        LifecycleEventType {
            name: name.into(),
            scope,
            registry: None,
            identity: Some(ProviderEvent(Arc::new(()))),
            signature: PhantomData,
        }
    }

    pub fn tag_provider() -> TagEventTypeProvider {
        TagEventTypeProvider
    }
}

pub struct TagEventTypeProvider;

impl TagEventTypeProvider {
    pub fn pre_flatten(
        &self,
        registry: Key,
    ) -> LifecycleEventType<ReloadableRegistrarEvent<Box<PreFlattenTagRegistrar>>> {
        LifecycleEventType {
            registry: Some(registry),
            ..LifecycleEventType::named("pre-flatten", OwnerScope::Bootstrap)
        }
    }

    pub fn post_flatten(
        &self,
        registry: Key,
    ) -> LifecycleEventType<ReloadableRegistrarEvent<Box<PostFlattenTagRegistrar>>> {
        LifecycleEventType {
            registry: Some(registry),
            ..LifecycleEventType::named("post-flatten", OwnerScope::Bootstrap)
        }
    }
}

type ErasedHandler = Box<dyn FnMut(&mut dyn Any)>;

struct RegisteredHandler {
    owner: PluginMeta,
    scope: OwnerScope,
    order: HandlerOrder,
    run: ErasedHandler,
}

#[derive(Default)]
pub struct LifecycleEvents {
    handlers: HashMap<EventKey, Vec<RegisteredHandler>>,
    blocks_plugin_reloading: bool,
}

impl LifecycleEvents {
    pub const COMMANDS: LifecycleEventType<
        ReloadableRegistrarEvent<super::super::command::Commands>,
    > = LifecycleEventType::named("commands", OwnerScope::Any);
    pub const TAGS: TagEventTypeProvider = TagEventTypeProvider;
    pub const DATAPACK_DISCOVERY: LifecycleEventType<RegistrarEvent<Box<dyn DatapackRegistrar>>> =
        LifecycleEventType::named("datapack_discovery", OwnerScope::Bootstrap);

    pub fn plugin_manager<'a>(
        &'a mut self,
        owner: &'a dyn LifecycleEventOwner,
    ) -> LifecycleEventManager<'a> {
        LifecycleEventManager {
            events: self,
            owner: owner.plugin_meta(),
            scope: OwnerScope::Plugin,
        }
    }

    pub(super) fn bootstrap_manager<'a>(
        &'a mut self,
        owner: &'a PluginMeta,
    ) -> LifecycleEventManager<'a> {
        LifecycleEventManager {
            events: self,
            owner,
            scope: OwnerScope::Bootstrap,
        }
    }

    pub fn remove_owner(&mut self, owner: &PluginMeta, scope: OwnerScope) {
        self.handlers.retain(|_, handlers| {
            handlers.retain(|handler| {
                handler.owner.name != owner.name
                    || (scope != OwnerScope::Any && handler.scope != scope)
            });
            !handlers.is_empty()
        });
    }

    pub fn blocks_plugin_reloading(&self) -> bool {
        self.blocks_plugin_reloading
    }

    pub fn dispatch<E: LifecycleEvent, M: 'static>(
        &mut self,
        ty: &LifecycleEventType<E, M>,
        event: &mut E,
    ) {
        self.dispatch_for(ty, event, OwnerScope::Any);
    }

    pub fn dispatch_for<E: LifecycleEvent, M: 'static>(
        &mut self,
        ty: &LifecycleEventType<E, M>,
        event: &mut E,
        scope: OwnerScope,
    ) {
        event.set_valid(true);
        let result = catch_unwind(AssertUnwindSafe(|| {
            if let Some(handlers) = self.handlers.get_mut(&ty.key()) {
                for handler in handlers
                    .iter_mut()
                    .filter(|handler| scope == OwnerScope::Any || scope == handler.scope)
                {
                    event.set_owner(Some(&handler.owner));
                    (handler.run)(event);
                    event.set_owner(None);
                }
            }
        }));
        if result.is_err() {
            event.set_owner(None);
        }
        event.set_valid(false);
        if let Err(payload) = result {
            resume_unwind(payload);
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct InvalidEventOwner {
    pub event: String,
    pub required: OwnerScope,
    pub actual: OwnerScope,
}

impl std::fmt::Display for InvalidEventOwner {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "event {} requires a {:?} owner, got {:?}",
            self.event, self.required, self.actual
        )
    }
}

impl std::error::Error for InvalidEventOwner {}

pub struct LifecycleEventManager<'a> {
    events: &'a mut LifecycleEvents,
    owner: &'a PluginMeta,
    scope: OwnerScope,
}

impl LifecycleEventManager<'_> {
    pub fn register<E: LifecycleEvent, M: 'static>(
        &mut self,
        ty: &LifecycleEventType<E, M>,
        handler: impl FnMut(&mut E) + 'static,
    ) -> Result<(), InvalidEventOwner> {
        self.register_event_handler(ty.new_handler(handler))
    }

    pub fn register_event_handler<E: LifecycleEvent, M>(
        &mut self,
        configuration: LifecycleEventHandlerConfiguration<E, M>,
    ) -> Result<(), InvalidEventOwner> {
        let LifecycleEventHandlerConfiguration {
            key,
            order,
            mut handler,
            ..
        } = configuration;
        if key.scope != OwnerScope::Any && key.scope != self.scope {
            return Err(InvalidEventOwner {
                event: key.name.into_owned(),
                required: key.scope,
                actual: self.scope,
            });
        }
        self.events.blocks_plugin_reloading |= self.scope == OwnerScope::Bootstrap;
        let handlers = self.events.handlers.entry(key).or_default();
        let index = handlers.partition_point(|registered| registered.order <= order);
        handlers.insert(
            index,
            RegisteredHandler {
                owner: self.owner.clone(),
                scope: self.scope,
                order,
                run: Box::new(move |event| {
                    if let Some(event) = event.downcast_mut::<E>() {
                        handler.run(event);
                    }
                }),
            },
        );
        Ok(())
    }
}

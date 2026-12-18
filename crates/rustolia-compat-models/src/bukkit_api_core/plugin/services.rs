use std::{
    any::{Any, TypeId},
    collections::HashMap,
    sync::Arc,
};

use super::PluginId;

#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub enum ServicePriority {
    Lowest,
    Low,
    #[default]
    Normal,
    High,
    Highest,
}

#[derive(Debug)]
pub struct RegisteredServiceProvider<T: ?Sized> {
    pub plugin: PluginId,
    pub priority: ServicePriority,
    pub provider: Arc<T>,
}

impl<T: ?Sized> Clone for RegisteredServiceProvider<T> {
    fn clone(&self) -> Self {
        Self {
            plugin: self.plugin.clone(),
            priority: self.priority,
            provider: Arc::clone(&self.provider),
        }
    }
}

type ErasedProvider = Arc<dyn Any + Send + Sync>;

#[derive(Clone)]
pub enum ServiceEvent {
    Registered {
        service: TypeId,
        plugin: PluginId,
        priority: ServicePriority,
    },
    Unregistered {
        service: TypeId,
        plugin: PluginId,
        priority: ServicePriority,
    },
}

pub trait ServicesManager {
    fn register<T: ?Sized + Send + Sync + 'static>(
        &mut self,
        provider: Arc<T>,
        plugin: PluginId,
        priority: ServicePriority,
    );
    fn unregister<T: ?Sized + Send + Sync + 'static>(&mut self, provider: &Arc<T>) -> usize;
    fn unregister_all(&mut self, plugin: &PluginId) -> usize;
    fn registrations<T: ?Sized + Send + Sync + 'static>(&self)
    -> Vec<RegisteredServiceProvider<T>>;
    fn known_services(&self) -> Vec<TypeId>;

    fn load<T: ?Sized + Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.registrations::<T>()
            .into_iter()
            .next()
            .map(|entry| entry.provider)
    }

    fn is_provided_for<T: ?Sized + Send + Sync + 'static>(&self) -> bool {
        self.load::<T>().is_some()
    }
}

struct Entry {
    plugin: PluginId,
    priority: ServicePriority,
    provider: ErasedProvider,
}

#[derive(Default)]
pub struct SimpleServicesManager {
    providers: HashMap<TypeId, Vec<Entry>>,
    events: Vec<ServiceEvent>,
}

impl SimpleServicesManager {
    pub fn drain_events(&mut self) -> impl Iterator<Item = ServiceEvent> + '_ {
        self.events.drain(..)
    }

    pub fn services_for(&self, plugin: &PluginId) -> Vec<TypeId> {
        self.providers
            .iter()
            .filter(|(_, entries)| entries.iter().any(|entry| &entry.plugin == plugin))
            .map(|(&service, _)| service)
            .collect()
    }

    fn remove(&mut self, mut matches: impl FnMut(TypeId, &Entry) -> bool) -> usize {
        let before = self.events.len();
        self.providers.retain(|&service, entries| {
            entries.retain(|entry| {
                if !matches(service, entry) {
                    return true;
                }
                self.events.push(ServiceEvent::Unregistered {
                    service,
                    plugin: entry.plugin.clone(),
                    priority: entry.priority,
                });
                false
            });
            !entries.is_empty()
        });
        self.events.len() - before
    }
}

impl ServicesManager for SimpleServicesManager {
    fn register<T: ?Sized + Send + Sync + 'static>(
        &mut self,
        provider: Arc<T>,
        plugin: PluginId,
        priority: ServicePriority,
    ) {
        let service = TypeId::of::<T>();
        let entries = self.providers.entry(service).or_default();
        // Java's binary search inserts at the first equal midpoint it visits.
        let (mut first, mut end) = (0, entries.len());
        while first < end {
            let midpoint = first + (end - first - 1) / 2;
            match entries[midpoint].priority.cmp(&priority) {
                std::cmp::Ordering::Greater => first = midpoint + 1,
                std::cmp::Ordering::Less => end = midpoint,
                std::cmp::Ordering::Equal => {
                    first = midpoint;
                    break;
                }
            }
        }
        entries.insert(
            first,
            Entry {
                plugin: plugin.clone(),
                priority,
                provider: Arc::new(provider),
            },
        );
        self.events.push(ServiceEvent::Registered {
            service,
            plugin,
            priority,
        });
    }

    fn unregister<T: ?Sized + Send + Sync + 'static>(&mut self, provider: &Arc<T>) -> usize {
        self.remove(|service, entry| {
            service == TypeId::of::<T>()
                && entry
                    .provider
                    .downcast_ref::<Arc<T>>()
                    .is_some_and(|value| Arc::ptr_eq(value, provider))
        })
    }

    fn unregister_all(&mut self, plugin: &PluginId) -> usize {
        self.remove(|_, entry| &entry.plugin == plugin)
    }

    fn registrations<T: ?Sized + Send + Sync + 'static>(
        &self,
    ) -> Vec<RegisteredServiceProvider<T>> {
        self.providers
            .get(&TypeId::of::<T>())
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                Some(RegisteredServiceProvider {
                    plugin: entry.plugin.clone(),
                    priority: entry.priority,
                    provider: Arc::clone(entry.provider.downcast_ref::<Arc<T>>()?),
                })
            })
            .collect()
    }

    fn known_services(&self) -> Vec<TypeId> {
        self.providers.keys().copied().collect()
    }

    fn load<T: ?Sized + Send + Sync + 'static>(&self) -> Option<Arc<T>> {
        self.providers
            .get(&TypeId::of::<T>())?
            .first()?
            .provider
            .downcast_ref::<Arc<T>>()
            .cloned()
    }
}

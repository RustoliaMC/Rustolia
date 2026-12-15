//! Plugin metadata, lifecycle, services, events and messaging.

mod description;
mod services;

pub mod java;
pub mod messaging;

pub use description::*;
pub use services::*;

use std::{
    any::{Any, TypeId},
    collections::{BTreeMap, BTreeSet, HashMap},
    fmt,
    path::Path,
    sync::Arc,
    time::{Duration, Instant},
};

use super::util::permissions::{DefaultPermissions, Permission};

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct PluginId(String);

impl PluginId {
    pub fn new(name: impl Into<String>) -> Self {
        Self(name.into().replace(' ', "_"))
    }
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PluginId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

macro_rules! plugin_errors {
    ($($name:ident),* $(,)?) => {
        $(
            #[derive(Clone, Debug, Eq, PartialEq)]
            pub struct $name(pub String);
            impl fmt::Display for $name {
                fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result { self.0.fmt(f) }
            }
            impl std::error::Error for $name {}
        )*
    };
}

plugin_errors!(
    AuthorNagException,
    IllegalPluginAccessException,
    InvalidPluginException,
    UnknownDependencyException
);

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PluginError {
    Invalid(InvalidPluginException),
    InvalidDescription(InvalidDescriptionException),
    IllegalAccess(IllegalPluginAccessException),
    UnknownDependency(UnknownDependencyException),
    Lifecycle { plugin: PluginId, message: String },
}

impl fmt::Display for PluginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid(error) => error.fmt(f),
            Self::InvalidDescription(error) => error.fmt(f),
            Self::IllegalAccess(error) => error.fmt(f),
            Self::UnknownDependency(error) => error.fmt(f),
            Self::Lifecycle { plugin, message } => write!(f, "{plugin}: {message}"),
        }
    }
}

impl std::error::Error for PluginError {}

pub trait Plugin: Send + Sync {
    fn id(&self) -> &PluginId;
    fn description(&self) -> &PluginDescriptionFile;
    fn data_folder(&self) -> &Path;
    fn is_enabled(&self) -> bool;
    fn set_enabled(&mut self, enabled: bool);
    fn on_load(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn on_enable(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn on_disable(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn resource(&self, _name: &str) -> Option<&[u8]> {
        None
    }
    fn namespace(&self) -> String {
        self.id().as_str().to_lowercase()
    }
    fn name(&self) -> &str {
        self.id().as_str()
    }
}

#[derive(Clone, Debug)]
pub struct PluginBase {
    id: PluginId,
    description: PluginDescriptionFile,
    data_folder: std::path::PathBuf,
    enabled: bool,
    naggable: bool,
}

impl PluginBase {
    pub fn new(description: PluginDescriptionFile, data_folder: std::path::PathBuf) -> Self {
        Self {
            id: PluginId::new(&description.name),
            description,
            data_folder,
            enabled: false,
            naggable: true,
        }
    }

    pub fn is_naggable(&self) -> bool {
        self.naggable
    }
    pub fn set_naggable(&mut self, naggable: bool) {
        self.naggable = naggable;
    }
}

impl PartialEq for PluginBase {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Eq for PluginBase {}

impl std::hash::Hash for PluginBase {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
    }
}

impl Plugin for PluginBase {
    fn id(&self) -> &PluginId {
        &self.id
    }
    fn description(&self) -> &PluginDescriptionFile {
        &self.description
    }
    fn data_folder(&self) -> &Path {
        &self.data_folder
    }
    fn is_enabled(&self) -> bool {
        self.enabled
    }
    fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

pub type PluginLogSink = dyn Fn(LogLevel, &str) + Send + Sync;

pub struct PluginLogger {
    prefix: String,
    sink: Arc<PluginLogSink>,
}

impl PluginLogger {
    pub fn new(description: &PluginDescriptionFile, sink: Arc<PluginLogSink>) -> Self {
        let prefix = description.prefix.as_deref().unwrap_or(&description.name);
        Self {
            prefix: format!("[{prefix}] "),
            sink,
        }
    }

    pub fn log(&self, level: LogLevel, message: &str) {
        (self.sink)(level, &format!("{}{message}", self.prefix));
    }
}

pub trait PluginLoader {
    fn can_load(&self, file: &Path) -> bool;
    fn description(
        &self,
        file: &Path,
    ) -> Result<PluginDescriptionFile, InvalidDescriptionException>;
    fn load(&self, file: &Path) -> Result<Box<dyn Plugin>, PluginError>;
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

pub trait Event: Any + Send {
    fn is_cancelled(&self) -> bool {
        false
    }
    fn is_asynchronous(&self) -> bool {
        false
    }
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

pub type EventExecutor = dyn Fn(&mut dyn Event) -> Result<(), String> + Send + Sync;

#[derive(Clone)]
pub struct RegisteredListener {
    pub plugin: PluginId,
    pub priority: EventPriority,
    pub ignore_cancelled: bool,
    pub executor: Arc<EventExecutor>,
}

impl RegisteredListener {
    pub fn call_event(&self, event: &mut dyn Event) -> Result<(), String> {
        if self.ignore_cancelled && event.is_cancelled() {
            return Ok(());
        }
        (self.executor)(event)
    }
}

pub struct TimedRegisteredListener {
    pub registration: RegisteredListener,
    pub count: u64,
    pub total_time: Duration,
    pub event_type: Option<TypeId>,
    pub has_multiple: bool,
}

impl TimedRegisteredListener {
    pub fn new(registration: RegisteredListener) -> Self {
        Self {
            registration,
            count: 0,
            total_time: Duration::ZERO,
            event_type: None,
            has_multiple: false,
        }
    }

    pub fn reset(&mut self) {
        self.count = 0;
        self.total_time = Duration::ZERO;
        self.event_type = None;
        self.has_multiple = false;
    }

    pub fn call_event(&mut self, event: &mut dyn Event) -> Result<(), String> {
        if event.is_asynchronous() {
            return self.registration.call_event(event);
        }
        let start = Instant::now();
        self.count += 1;
        let kind = (*event.as_any_mut()).type_id();
        self.has_multiple |= self.event_type.is_some_and(|first| first != kind);
        self.event_type.get_or_insert(kind);
        self.registration.call_event(event)?;
        self.total_time += start.elapsed();
        Ok(())
    }
}

pub trait PluginManager {
    fn plugin(&self, name: &str) -> Option<&dyn Plugin>;
    fn plugins(&self) -> Vec<&dyn Plugin>;
    fn enable(&mut self, name: &str) -> Result<(), PluginError>;
    fn disable(&mut self, name: &str) -> Result<(), PluginError>;
    fn call_event(&self, event: &mut dyn Event) -> Vec<(PluginId, String)>;
}

#[derive(Default)]
pub struct SimplePluginManager {
    plugins: Vec<Box<dyn Plugin>>,
    lookup: BTreeMap<PluginId, usize>,
    pub permissions: DefaultPermissions,
    pub services: SimpleServicesManager,
    pub messenger: messaging::StandardMessenger,
    listeners: HashMap<TypeId, Vec<RegisteredListener>>,
}

impl SimplePluginManager {
    pub fn load(&mut self, mut plugin: Box<dyn Plugin>) -> Result<PluginId, PluginError> {
        let id = plugin.id().clone();
        if self.lookup.contains_key(&id) {
            return Err(invalid(format!("duplicate plugin {id}")));
        }
        for dependency in &plugin.description().depend {
            if self.plugin(dependency).is_none() {
                return Err(PluginError::UnknownDependency(UnknownDependencyException(
                    dependency.clone(),
                )));
            }
        }
        plugin.on_load().map_err(|message| PluginError::Lifecycle {
            plugin: id.clone(),
            message,
        })?;
        let index = self.plugins.len();
        for alias in &plugin.description().provides {
            self.lookup.entry(PluginId::new(alias)).or_insert(index);
        }
        self.lookup.insert(id.clone(), index);
        self.plugins.push(plugin);
        Ok(id)
    }

    pub fn load_all(
        &mut self,
        candidates: Vec<Box<dyn Plugin>>,
    ) -> Vec<Result<PluginId, PluginError>> {
        let mut pending: BTreeMap<_, _> = BTreeMap::new();
        let mut results = Vec::new();
        for plugin in candidates {
            let id = plugin.id().clone();
            match pending.entry(id) {
                std::collections::btree_map::Entry::Occupied(entry) => {
                    results.push(Err(invalid(format!("duplicate candidate {}", entry.key()))));
                }
                std::collections::btree_map::Entry::Vacant(entry) => {
                    entry.insert(plugin);
                }
            }
        }

        while !pending.is_empty() {
            let mut available = BTreeSet::new();
            for (name, plugin) in &pending {
                available.insert(name.as_str().to_owned());
                available.extend(plugin.description().provides.iter().cloned());
            }
            let mut eligible = pending.iter().filter(|(_, plugin)| {
                plugin
                    .description()
                    .depend
                    .iter()
                    .all(|dependency| self.plugin(dependency).is_some())
            });
            let first_eligible = eligible.next();
            let selected = first_eligible
                .into_iter()
                .chain(eligible)
                .find(|(id, plugin)| {
                    plugin.description().soft_depend.iter().all(|dependency| {
                        self.plugin(dependency).is_some()
                            || !available.contains(dependency.as_str())
                    }) && pending.values().all(|other| {
                        !other
                            .description()
                            .load_before
                            .iter()
                            .any(|target| target == id.as_str())
                    })
                })
                .or(first_eligible)
                .map(|(id, _)| id.clone());

            if let Some(id) = selected {
                if let Some(plugin) = pending.remove(&id) {
                    results.push(self.load(plugin));
                }
            } else if let Some((id, dependency)) = pending.iter().find_map(|(id, plugin)| {
                plugin
                    .description()
                    .depend
                    .iter()
                    .find(|dependency| {
                        self.plugin(dependency).is_none()
                            && !available.contains(dependency.as_str())
                    })
                    .map(|dependency| (id.clone(), dependency.clone()))
            }) {
                pending.remove(&id);
                results.push(Err(PluginError::UnknownDependency(
                    UnknownDependencyException(dependency),
                )));
            } else {
                results.extend(
                    pending
                        .into_keys()
                        .map(|id| Err(invalid(format!("circular dependency involving {id}")))),
                );
                break;
            }
        }
        results
    }

    pub fn register_event<T: Event>(
        &mut self,
        listener: RegisteredListener,
    ) -> Result<(), PluginError> {
        if !self
            .plugin(listener.plugin.as_str())
            .is_some_and(Plugin::is_enabled)
        {
            return Err(PluginError::IllegalAccess(IllegalPluginAccessException(
                format!("plugin {} is disabled", listener.plugin),
            )));
        }
        let listeners = self.listeners.entry(TypeId::of::<T>()).or_default();
        let index = listeners.partition_point(|entry| entry.priority <= listener.priority);
        listeners.insert(index, listener);
        Ok(())
    }

    pub fn enable_phase(&mut self, order: PluginLoadOrder) -> Vec<Result<(), PluginError>> {
        let ids: Vec<_> = self
            .plugins
            .iter()
            .filter(|plugin| plugin.description().load_order == order)
            .map(|plugin| plugin.id().clone())
            .collect();
        ids.iter().map(|id| self.enable(id.as_str())).collect()
    }

    pub fn disable_all(&mut self) -> Vec<Result<(), PluginError>> {
        let ids: Vec<_> = self
            .plugins
            .iter()
            .rev()
            .map(|plugin| plugin.id().clone())
            .collect();
        ids.iter().map(|id| self.disable(id.as_str())).collect()
    }

    pub fn clear(&mut self) -> Vec<Result<(), PluginError>> {
        let results = self.disable_all();
        self.plugins.clear();
        self.lookup.clear();
        self.listeners.clear();
        self.permissions = DefaultPermissions::default();
        results
    }

    pub fn add_permission(&mut self, permission: Permission) -> Result<&Permission, PluginError> {
        if self.permissions.get(&permission.name).is_some() {
            return Err(invalid(format!(
                "permission {} is already registered",
                permission.name
            )));
        }
        Ok(self.permissions.register(permission, None))
    }
}

impl PluginManager for SimplePluginManager {
    fn plugin(&self, name: &str) -> Option<&dyn Plugin> {
        self.lookup
            .get(&PluginId::new(name))
            .map(|&index| self.plugins[index].as_ref())
    }

    fn plugins(&self) -> Vec<&dyn Plugin> {
        self.plugins.iter().map(Box::as_ref).collect()
    }

    fn enable(&mut self, name: &str) -> Result<(), PluginError> {
        let index = *self
            .lookup
            .get(&PluginId::new(name))
            .ok_or_else(|| invalid(format!("unknown plugin {name}")))?;
        let plugin = &mut self.plugins[index];
        if plugin.is_enabled() {
            return Ok(());
        }
        plugin.set_enabled(true);
        if let Err(message) = plugin.on_enable() {
            let id = plugin.id().clone();
            let _ = self.disable(id.as_str());
            return Err(PluginError::Lifecycle {
                plugin: id,
                message,
            });
        }
        let permissions = plugin.description().permissions.clone();
        for permission in permissions {
            self.permissions.register(permission, None);
        }
        Ok(())
    }

    fn disable(&mut self, name: &str) -> Result<(), PluginError> {
        use messaging::Messenger;
        let index = *self
            .lookup
            .get(&PluginId::new(name))
            .ok_or_else(|| invalid(format!("unknown plugin {name}")))?;
        let plugin = &mut self.plugins[index];
        if !plugin.is_enabled() {
            return Ok(());
        }
        let id = plugin.id().clone();
        plugin.set_enabled(false);
        let result = plugin.on_disable();
        self.listeners.retain(|_, registrations| {
            registrations.retain(|listener| listener.plugin != id);
            !registrations.is_empty()
        });
        self.services.unregister_all(&id);
        let _ = self.messenger.unregister_outgoing(&id, None);
        let _ = self.messenger.unregister_incoming(&id, None, None);
        result.map_err(|message| PluginError::Lifecycle {
            plugin: id,
            message,
        })
    }

    fn call_event(&self, event: &mut dyn Event) -> Vec<(PluginId, String)> {
        let kind = (*event.as_any_mut()).type_id();
        self.listeners
            .get(&kind)
            .into_iter()
            .flatten()
            .filter_map(|listener| {
                self.plugin(listener.plugin.as_str())
                    .filter(|plugin| plugin.is_enabled())?;
                listener
                    .call_event(event)
                    .err()
                    .map(|error| (listener.plugin.clone(), error))
            })
            .collect()
    }
}

fn invalid(message: String) -> PluginError {
    PluginError::Invalid(InvalidPluginException(message))
}

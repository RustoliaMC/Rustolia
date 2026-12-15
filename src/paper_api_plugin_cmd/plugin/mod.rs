//! Plugin bootstrap, loading, permissions and lifecycle events.

mod lifecycle;
mod loader;
mod permission;
mod registrar;

pub use lifecycle::*;
pub use loader::*;
pub use permission::*;
pub use registrar::*;

use super::Component;
use std::path::Path;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PluginLoadOrder {
    Startup,
    #[default]
    PostWorld,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginMeta {
    pub name: String,
    pub main_class: String,
    pub load_order: PluginLoadOrder,
    pub version: String,
    pub logger_prefix: Option<String>,
    pub dependencies: Vec<String>,
    pub soft_dependencies: Vec<String>,
    pub load_before: Vec<String>,
    pub provides: Vec<String>,
    pub authors: Vec<String>,
    pub contributors: Vec<String>,
    pub description: Option<String>,
    pub website: Option<String>,
    pub permissions: Vec<Permission>,
    pub permission_default: PermissionDefault,
    pub api_version: Option<String>,
    pub folia_supported: bool,
}

impl PluginMeta {
    pub fn display_name(&self) -> String {
        format!("{} v{}", self.name, self.version)
    }

    pub fn namespace(&self) -> String {
        self.name.to_lowercase()
    }

    pub fn is_folia_supported(&self) -> bool {
        self.folia_supported
    }
}

pub trait ComponentLogger {
    fn log(&self, level: LogLevel, message: &Component);
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LogLevel {
    Trace,
    Debug,
    Info,
    Warn,
    Error,
}

pub trait PluginProviderContext {
    fn configuration(&self) -> &PluginMeta;
    fn data_directory(&self) -> &Path;
    fn logger(&self) -> &dyn ComponentLogger;
    fn plugin_source(&self) -> &Path;
}

pub struct BootstrapContext<'a> {
    provider: &'a dyn PluginProviderContext,
    events: &'a mut LifecycleEvents,
}

impl<'a> BootstrapContext<'a> {
    pub fn new(provider: &'a dyn PluginProviderContext, events: &'a mut LifecycleEvents) -> Self {
        Self { provider, events }
    }

    pub fn lifecycle_manager(&mut self) -> LifecycleEventManager<'_> {
        self.events.bootstrap_manager(self.provider.configuration())
    }
}

impl LifecycleEventOwner for BootstrapContext<'_> {
    fn plugin_meta(&self) -> &PluginMeta {
        self.configuration()
    }
}

impl PluginProviderContext for BootstrapContext<'_> {
    fn configuration(&self) -> &PluginMeta {
        self.provider.configuration()
    }

    fn data_directory(&self) -> &Path {
        self.provider.data_directory()
    }

    fn logger(&self) -> &dyn ComponentLogger {
        self.provider.logger()
    }

    fn plugin_source(&self) -> &Path {
        self.provider.plugin_source()
    }
}

pub trait PluginBootstrap {
    type Plugin;

    fn bootstrap(&mut self, context: &mut BootstrapContext<'_>);

    fn create_plugin(
        &self,
        context: &dyn PluginProviderContext,
        loader: &dyn ProviderUtil<Self::Plugin>,
    ) -> Result<Self::Plugin, PluginCreationError> {
        load_class(loader, &context.configuration().main_class, || {})
    }
}

/// Adapter for the bootstrapper's class loader. It loads a class of the expected
/// plugin type and invokes its declared zero-argument constructor.
pub trait ProviderUtil<T> {
    fn load_class(&self, class: &str) -> Result<T, PluginCreationError>;
}

pub fn load_class<T>(
    loader: &dyn ProviderUtil<T>,
    class: &str,
    on_error: impl FnOnce(),
) -> Result<T, PluginCreationError> {
    loader.load_class(class).inspect_err(|_| on_error())
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PluginCreationError(pub String);

impl std::fmt::Display for PluginCreationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PluginCreationError {}

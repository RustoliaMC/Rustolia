//! Contracts for a trusted JVM adapter and the authoritative server.

use std::path::{Path, PathBuf};

use super::{
    classloading::Classloading,
    dependency::DependencyContext,
    event::{EventOwner, LifecycleEventManager},
    metadata::PluginMeta,
    permission::PermissibleHandle,
};

macro_rules! handle {
    ($($name:ident),+ $(,)?) => {
        $(
            #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
            pub struct $name(pub u64);
        )+
    };
}

handle!(
    ProviderId,
    LoaderHandle,
    BootstrapHandle,
    PluginHandle,
    HandlerHandle,
    TaskHandle
);

pub struct ProviderContext<'a> {
    pub id: ProviderId,
    pub meta: &'a PluginMeta,
    pub source: &'a Path,
    pub data_directory: &'a Path,
}

pub struct EntryContext<'a> {
    pub provider: ProviderContext<'a>,
    pub owner: EventOwner,
    pub lifecycle: &'a LifecycleEventManager,
    pub dependencies: &'a DependencyContext,
    pub classloading: &'a Classloading,
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LibraryStore {
    paths: Vec<PathBuf>,
}

impl LibraryStore {
    pub fn add(&mut self, path: impl Into<PathBuf>) {
        self.paths.push(path.into());
    }

    pub fn paths(&self) -> &[PathBuf] {
        &self.paths
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PluginNotification {
    Enabled,
    Disabling,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cleanup {
    FlushLogs,
    GlobalTasks,
    AsyncTasks,
    Services,
    Listeners,
    Channels,
    ChunkTickets,
}

/// The adapter owns Java instances, class definition, remapping, and JVM exceptions.
/// Each failed constructor is responsible for rolling back objects it did not return.
pub trait PluginHost {
    type Error: std::fmt::Display;

    /// Runs the declared loader (if present) and resolves its libraries in registration order.
    fn prepare_loader(
        &mut self,
        context: &ProviderContext<'_>,
        libraries: &mut LibraryStore,
    ) -> Result<LoaderHandle, Self::Error>;

    fn create_bootstrap(
        &mut self,
        loader: LoaderHandle,
        context: &EntryContext<'_>,
    ) -> Result<BootstrapHandle, Self::Error>;

    fn bootstrap(
        &mut self,
        bootstrap: BootstrapHandle,
        context: &EntryContext<'_>,
    ) -> Result<(), Self::Error>;

    fn create_plugin(
        &mut self,
        loader: LoaderHandle,
        bootstrap: Option<BootstrapHandle>,
        context: &EntryContext<'_>,
    ) -> Result<PluginHandle, Self::Error>;

    fn on_load(
        &mut self,
        plugin: PluginHandle,
        context: &EntryContext<'_>,
    ) -> Result<(), Self::Error>;

    /// Called before onEnable for Bukkit descriptors.
    fn register_commands(
        &mut self,
        _plugin: PluginHandle,
        _meta: &PluginMeta,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    fn set_enabled(
        &mut self,
        plugin: PluginHandle,
        enabled: bool,
        context: &EntryContext<'_>,
    ) -> Result<(), Self::Error>;

    fn notify(
        &mut self,
        _plugin: PluginHandle,
        _event: PluginNotification,
    ) -> Result<(), Self::Error> {
        Ok(())
    }

    fn bake_listeners(&mut self) {}

    fn cleanup(&mut self, _plugin: PluginHandle, _step: Cleanup) -> Result<(), Self::Error> {
        Ok(())
    }

    fn recalculate_permissions(&mut self, _who: PermissibleHandle) {}

    fn release_plugin(&mut self, _plugin: PluginHandle) {}
    fn release_bootstrap(&mut self, _bootstrap: BootstrapHandle) {}
    fn close_loader(&mut self, loader: LoaderHandle) -> Result<(), Self::Error>;
}

/// Implemented by the existing server authority. Scope is a server-issued world,
/// region or entity handle. Submission goes through the owner scheduler.
pub trait ServerAuthority {
    type Scope;
    type Query;
    type Snapshot;
    type Intent;
    type Error;

    fn read(
        &self,
        plugin: PluginHandle,
        scope: &Self::Scope,
        query: Self::Query,
    ) -> Result<Self::Snapshot, Self::Error>;

    fn submit(
        &self,
        plugin: PluginHandle,
        scope: &Self::Scope,
        intent: Self::Intent,
    ) -> Result<TaskHandle, Self::Error>;
}

//! Launch and runtime entrypoint storage. The registry is owned by the server
//! startup thread. Java callbacks receive registration and dependency contexts.

use std::{collections::HashSet, path::PathBuf};

use super::{
    classloading::{ClassLoaderGroup, Classloading},
    dependency::{
        CyclePolicy, DependencyContext, DependencyCycle, LoadingStrategy, Rejection, resolve,
    },
    event::{EventOwner, LifecycleEventManager, OwnerKind},
    host::{
        BootstrapHandle, Cleanup, EntryContext, LibraryStore, LoaderHandle, PluginHandle,
        PluginHost, PluginNotification, ProviderContext, ProviderId,
    },
    metadata::{DependencyPhase, EnablePhase, MetadataError, PluginKind},
    permission::PermissionManager,
    source::PluginSource,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Entrypoint {
    Bootstrapper,
    Plugin,
}

impl Entrypoint {
    fn phase(self) -> DependencyPhase {
        match self {
            Self::Bootstrapper => DependencyPhase::Bootstrap,
            Self::Plugin => DependencyPhase::Server,
        }
    }

    fn owner(self, provider: ProviderId) -> EventOwner {
        EventOwner {
            provider,
            kind: match self {
                Self::Bootstrapper => OwnerKind::Bootstrap,
                Self::Plugin => OwnerKind::Plugin,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProviderStatus {
    Registered,
    Initialized,
    Errored,
    Enabled,
    Disabled,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Operation {
    Prepare,
    Bootstrap,
    Construct,
    Load,
    Permissions,
    Commands,
    Enable,
    Disable,
    Notification,
    Cleanup(Cleanup),
    Close,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Failure {
    pub provider: ProviderId,
    pub operation: Operation,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct EnterReport {
    pub initialized: Vec<ProviderId>,
    pub rejected: Vec<Rejection>,
    pub recovered_cycles: Vec<DependencyCycle>,
    pub rejected_cycle: Option<DependencyCycle>,
    pub rejected_sources: Vec<(PathBuf, RuntimeSourceError)>,
    pub failures: Vec<Failure>,
}

#[derive(Debug)]
pub enum RuntimeSourceError {
    Metadata(MetadataError),
    PaperPlugin,
}

#[derive(Debug)]
pub enum RegistryError {
    Metadata(MetadataError),
    WrongEntrypoint,
    MultipleRuntimeProviders,
    RuntimePaperPlugin,
    UnknownRuntimeDependency(Vec<String>),
    Cycle(DependencyCycle),
    RuntimeLoadFailed(Box<EnterReport>),
    ReloadBlocked,
}

impl std::fmt::Display for RegistryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Metadata(error) => error.fmt(f),
            Self::WrongEntrypoint => write!(f, "entrypoint is unavailable in this launch phase"),
            Self::MultipleRuntimeProviders => {
                write!(f, "single-plugin storage received multiple providers")
            }
            Self::RuntimePaperPlugin => write!(f, "Paper plugins cannot be registered at runtime"),
            Self::UnknownRuntimeDependency(missing) => {
                write!(f, "unknown runtime dependencies: {}", missing.join(", "))
            }
            Self::Cycle(cycle) => cycle.fmt(f),
            Self::RuntimeLoadFailed(_) => write!(f, "runtime provider failed to load"),
            Self::ReloadBlocked => write!(f, "a bootstrap lifecycle handler blocks reload"),
        }
    }
}

impl std::error::Error for RegistryError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Metadata(error) => Some(error),
            Self::Cycle(cycle) => Some(cycle),
            _ => None,
        }
    }
}

struct Provider {
    id: ProviderId,
    source: PluginSource,
    data_directory: PathBuf,
    loader: Option<LoaderHandle>,
    bootstrap: Option<BootstrapHandle>,
    instance: Option<PluginHandle>,
    bootstrap_status: Option<ProviderStatus>,
    server_status: ProviderStatus,
}

impl Provider {
    fn context(&self) -> ProviderContext<'_> {
        ProviderContext {
            id: self.id,
            meta: &self.source.meta,
            source: &self.source.path,
            data_directory: &self.data_directory,
        }
    }

    fn status(&self, entrypoint: Entrypoint) -> Option<ProviderStatus> {
        match entrypoint {
            Entrypoint::Bootstrapper => self.bootstrap_status,
            Entrypoint::Plugin => Some(self.server_status),
        }
    }

    fn set_status(&mut self, entrypoint: Entrypoint, status: ProviderStatus) {
        match entrypoint {
            Entrypoint::Bootstrapper => self.bootstrap_status = Some(status),
            Entrypoint::Plugin => self.server_status = status,
        }
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Launch {
    Registration,
    BootstrapEntered,
    ServerEntered,
    Stopped,
}

pub struct PluginRegistry {
    directory: PathBuf,
    providers: Vec<Provider>,
    loaded: Vec<ProviderId>,
    first_provider: usize,
    launch: Launch,
    strategy: LoadingStrategy,
    cycle_policy: CyclePolicy,
    lifecycle: LifecycleEventManager,
    classloading: Classloading,
    permissions: PermissionManager,
    dependencies: DependencyContext,
}

impl PluginRegistry {
    pub fn new(directory: impl Into<PathBuf>) -> Self {
        Self {
            directory: directory.into(),
            providers: Vec::new(),
            loaded: Vec::new(),
            first_provider: 0,
            launch: Launch::Registration,
            strategy: LoadingStrategy::Modern,
            cycle_policy: CyclePolicy::Paper,
            lifecycle: LifecycleEventManager::default(),
            classloading: Classloading::default(),
            permissions: PermissionManager::default(),
            dependencies: DependencyContext::default(),
        }
    }

    pub fn with_loading_policy(
        mut self,
        strategy: LoadingStrategy,
        cycle_policy: CyclePolicy,
    ) -> Self {
        self.strategy = strategy;
        self.cycle_policy = cycle_policy;
        self
    }

    pub fn lifecycle(&self) -> &LifecycleEventManager {
        &self.lifecycle
    }
    pub fn permissions(&self) -> &PermissionManager {
        &self.permissions
    }
    pub fn permissions_mut(&mut self) -> &mut PermissionManager {
        &mut self.permissions
    }
    pub fn dependencies(&self) -> &DependencyContext {
        &self.dependencies
    }

    pub fn register(&mut self, source: PluginSource) -> Result<ProviderId, RegistryError> {
        if self.launch != Launch::Registration {
            return Err(RegistryError::WrongEntrypoint);
        }
        source
            .meta
            .validate_for_canvas()
            .map_err(RegistryError::Metadata)?;
        Ok(self.store(source))
    }

    fn store(&mut self, source: PluginSource) -> ProviderId {
        let id = ProviderId(self.providers.len() as u64);
        let data_directory = self.directory.join(source.meta.name());
        let bootstrap_status = (source.meta.kind() == PluginKind::Paper
            && source.meta.bootstrapper.is_some())
        .then_some(ProviderStatus::Registered);
        self.providers.push(Provider {
            id,
            source,
            data_directory,
            bootstrap_status,
            server_status: ProviderStatus::Registered,
            loader: None,
            bootstrap: None,
            instance: None,
        });
        id
    }

    pub fn registered(
        &self,
        entrypoint: Entrypoint,
    ) -> impl Iterator<Item = (ProviderId, &PluginSource)> {
        self.providers[self.first_provider..]
            .iter()
            .filter(move |provider| provider.status(entrypoint).is_some())
            .map(|provider| (provider.id, &provider.source))
    }

    pub fn status(&self, id: ProviderId, entrypoint: Entrypoint) -> Option<ProviderStatus> {
        usize::try_from(id.0)
            .ok()
            .and_then(|index| self.providers.get(index))?
            .status(entrypoint)
    }

    pub fn lookup(&self, name: &str) -> Option<(ProviderId, PluginHandle)> {
        let name = name.replace(' ', "_").to_lowercase();
        let mut alias = None;
        for id in &self.loaded {
            let provider = &self.providers[id.0 as usize];
            if let Some(handle) = provider.instance {
                if provider.source.meta.name().to_lowercase() == name {
                    return Some((*id, handle));
                }
                if alias.is_none()
                    && provider
                        .source
                        .meta
                        .provides
                        .iter()
                        .any(|name_alias| name_alias.to_lowercase() == name)
                {
                    alias = Some((*id, handle));
                }
            }
        }
        alias
    }

    pub fn enter(
        &mut self,
        entrypoint: Entrypoint,
        host: &mut impl PluginHost,
    ) -> Result<EnterReport, RegistryError> {
        let next = match (self.launch, entrypoint) {
            (Launch::Registration, Entrypoint::Bootstrapper) => Launch::BootstrapEntered,
            (Launch::BootstrapEntered, Entrypoint::Plugin) => Launch::ServerEntered,
            _ => return Err(RegistryError::WrongEntrypoint),
        };
        let providers = self.providers[self.first_provider..]
            .iter()
            .map(|provider| provider.id)
            .collect::<Vec<_>>();
        let mut report = EnterReport::default();
        if entrypoint == Entrypoint::Bootstrapper {
            self.prepare(&providers, host, &mut report);
        }
        self.launch = next;
        if let Err(error) = self.enter_providers(entrypoint, &providers, host, &mut report) {
            self.shutdown(host, true);
            return Err(error);
        }
        Ok(report)
    }

    fn prepare(
        &mut self,
        ids: &[ProviderId],
        host: &mut impl PluginHost,
        report: &mut EnterReport,
    ) {
        for &id in ids {
            let provider = &mut self.providers[id.0 as usize];
            let mut libraries = LibraryStore::default();
            match host.prepare_loader(&provider.context(), &mut libraries) {
                Ok(loader) => {
                    provider.loader = Some(loader);
                    let meta = &provider.source.meta;
                    if meta.open_classloader {
                        self.classloading
                            .configure(loader, meta, &DependencyContext::default());
                    } else if meta.kind() == PluginKind::Paper {
                        self.classloading.register(
                            loader,
                            meta,
                            ClassLoaderGroup::Singleton,
                            DependencyContext::default(),
                        );
                    }
                }
                Err(error) => {
                    report.failures.push(failure(id, Operation::Prepare, error));
                    provider.server_status = ProviderStatus::Errored;
                    if provider.bootstrap_status.is_some() {
                        provider.bootstrap_status = Some(ProviderStatus::Errored);
                    }
                }
            }
        }
    }

    fn enter_providers(
        &mut self,
        entrypoint: Entrypoint,
        ids: &[ProviderId],
        host: &mut impl PluginHost,
        report: &mut EnterReport,
    ) -> Result<(), RegistryError> {
        if entrypoint == Entrypoint::Plugin {
            for &id in ids {
                let provider = &mut self.providers[id.0 as usize];
                if provider.bootstrap_status == Some(ProviderStatus::Errored) {
                    provider.server_status = ProviderStatus::Errored;
                }
            }
        }
        let selected: Vec<_> = ids
            .iter()
            .copied()
            .filter(|id| {
                let provider = &self.providers[id.0 as usize];
                provider.status(entrypoint) == Some(ProviderStatus::Registered)
                    && provider.bootstrap_status != Some(ProviderStatus::Errored)
            })
            .collect();
        let candidates: Vec<_> = selected
            .iter()
            .map(|id| &self.providers[id.0 as usize].source.meta)
            .collect();
        let existing: Vec<_> = self
            .loaded
            .iter()
            .map(|id| &self.providers[id.0 as usize].source.meta)
            .collect();
        let plan = resolve(
            &candidates,
            &existing,
            entrypoint.phase(),
            self.strategy,
            self.cycle_policy,
        )
        .map_err(RegistryError::Cycle)?;
        let by_name: std::collections::HashMap<_, _> = selected
            .iter()
            .zip(&candidates)
            .map(|(&id, meta)| (meta.name(), id))
            .collect();
        let ordered: Vec<_> = plan
            .ordered
            .iter()
            .filter_map(|meta| by_name.get(meta.name()).copied())
            .collect();
        let resolved: HashSet<_> = ordered.iter().copied().collect();
        let dependencies = plan.context;
        report.rejected.extend(plan.rejected);
        report.recovered_cycles.extend(plan.recovered_cycles);
        for id in selected {
            if !resolved.contains(&id) {
                self.providers[id.0 as usize].set_status(entrypoint, ProviderStatus::Errored);
            }
        }

        for id in ordered {
            if entrypoint == Entrypoint::Plugin
                && self
                    .lookup(self.providers[id.0 as usize].source.meta.name())
                    .is_some()
            {
                let provider = &mut self.providers[id.0 as usize];
                provider.server_status = ProviderStatus::Errored;
                report.rejected.push(Rejection::Duplicate {
                    plugin: provider.source.meta.name().to_owned(),
                });
                continue;
            }
            if entrypoint == Entrypoint::Plugin && self.strategy == LoadingStrategy::Legacy {
                let missing = self.legacy_missing(id);
                if !missing.is_empty() {
                    let provider = &mut self.providers[id.0 as usize];
                    provider.server_status = ProviderStatus::Errored;
                    report.rejected.push(Rejection::Missing {
                        plugin: provider.source.meta.name().to_owned(),
                        dependencies: missing,
                    });
                    continue;
                }
            }
            let provider = &mut self.providers[id.0 as usize];
            let Some(loader) = provider.loader else {
                continue;
            };
            self.classloading
                .configure(loader, &provider.source.meta, &dependencies);
            let owner = entrypoint.owner(id);
            let context = EntryContext {
                provider: provider.context(),
                owner,
                lifecycle: &self.lifecycle,
                dependencies: &dependencies,
                classloading: &self.classloading,
            };
            let _ = self.lifecycle.open(owner);
            let result = match entrypoint {
                Entrypoint::Bootstrapper => {
                    let result = host
                        .create_bootstrap(loader, &context)
                        .and_then(|bootstrap| {
                            if let Err(error) = host.bootstrap(bootstrap, &context) {
                                host.release_bootstrap(bootstrap);
                                return Err(error);
                            }
                            Ok(bootstrap)
                        });
                    let _ = self.lifecycle.lock(owner);
                    result
                        .map(|bootstrap| provider.bootstrap = Some(bootstrap))
                        .map_err(|error| failure(id, Operation::Bootstrap, error))
                }
                Entrypoint::Plugin => host
                    .create_plugin(loader, provider.bootstrap, &context)
                    .map(|instance| {
                        provider.instance = Some(instance);
                        self.loaded.push(id);
                    })
                    .map_err(|error| failure(id, Operation::Construct, error)),
            };
            match result {
                Ok(()) => {
                    provider.set_status(entrypoint, ProviderStatus::Initialized);
                    report.initialized.push(id);
                }
                Err(error) => {
                    provider.set_status(entrypoint, ProviderStatus::Errored);
                    let _ = self.lifecycle.unregister(id);
                    if let Some(loader) = provider.loader {
                        self.classloading.unregister(loader);
                    }
                    report.failures.push(error);
                }
            }
        }
        if entrypoint == Entrypoint::Plugin {
            self.dependencies = DependencyContext::new(
                DependencyPhase::Server,
                self.loaded
                    .iter()
                    .map(|id| &self.providers[id.0 as usize].source.meta),
            );
            // ServerPluginProviderStorage defers onLoad until every instance exists.
            for &id in &report.initialized {
                let provider = &self.providers[id.0 as usize];
                if let Some(instance) = provider.instance {
                    let context = self.context(provider, Entrypoint::Plugin);
                    record(
                        &mut report.failures,
                        id,
                        Operation::Load,
                        host.on_load(instance, &context),
                    );
                }
            }
            for &id in ids {
                if self.providers[id.0 as usize].instance.is_none() {
                    self.release_loader(id, host, &mut report.failures);
                }
            }
        }
        Ok(())
    }

    fn legacy_missing(&self, id: ProviderId) -> Vec<String> {
        self.providers[id.0 as usize]
            .source
            .meta
            .dependencies(DependencyPhase::Server)
            .iter()
            .filter(|dep| dep.required && dep.join_classpath)
            .filter(|dep| {
                !self.loaded.iter().any(|id| {
                    let meta = &self.providers[id.0 as usize].source.meta;
                    meta.name() == dep.name || meta.provides.contains(&dep.name)
                })
            })
            .map(|dep| dep.name.clone())
            .collect()
    }

    pub fn runtime_single(
        &mut self,
        sources: impl IntoIterator<Item = PluginSource>,
        host: &mut impl PluginHost,
    ) -> Result<Option<ProviderId>, RegistryError> {
        self.check_runtime()?;
        let mut sources = sources.into_iter();
        let Some(source) = sources.next() else {
            return Ok(None);
        };
        if sources.next().is_some() {
            return Err(RegistryError::MultipleRuntimeProviders);
        }
        if source.meta.kind() == PluginKind::Paper {
            return Err(RegistryError::RuntimePaperPlugin);
        }
        source
            .meta
            .validate_for_canvas()
            .map_err(RegistryError::Metadata)?;
        let report = self.runtime_batch([source], host)?;
        if let Some(&id) = report.initialized.first() {
            return Ok(Some(id));
        }
        if let Some(Rejection::Missing { dependencies, .. }) = report.rejected.first() {
            return Err(RegistryError::UnknownRuntimeDependency(
                dependencies.clone(),
            ));
        }
        Err(RegistryError::RuntimeLoadFailed(Box::new(report)))
    }

    pub fn runtime_batch(
        &mut self,
        sources: impl IntoIterator<Item = PluginSource>,
        host: &mut impl PluginHost,
    ) -> Result<EnterReport, RegistryError> {
        self.check_runtime()?;
        let mut ids = Vec::new();
        let mut report = EnterReport::default();
        for source in sources {
            if source.meta.kind() == PluginKind::Paper {
                report
                    .rejected_sources
                    .push((source.path, RuntimeSourceError::PaperPlugin));
            } else if let Err(error) = source.meta.validate_for_canvas() {
                report
                    .rejected_sources
                    .push((source.path, RuntimeSourceError::Metadata(error)));
            } else {
                ids.push(self.store(source));
            }
        }
        self.prepare(&ids, host, &mut report);
        if let Err(RegistryError::Cycle(cycle)) =
            self.enter_providers(Entrypoint::Plugin, &ids, host, &mut report)
        {
            for id in ids {
                self.providers[id.0 as usize].server_status = ProviderStatus::Errored;
                self.release_loader(id, host, &mut report.failures);
            }
            report.rejected_cycle = Some(cycle);
        }
        Ok(report)
    }

    fn check_runtime(&self) -> Result<(), RegistryError> {
        if self.launch != Launch::ServerEntered {
            return Err(RegistryError::WrongEntrypoint);
        }
        Ok(())
    }

    fn context<'a>(&'a self, provider: &'a Provider, entrypoint: Entrypoint) -> EntryContext<'a> {
        EntryContext {
            provider: provider.context(),
            owner: entrypoint.owner(provider.id),
            lifecycle: &self.lifecycle,
            dependencies: &self.dependencies,
            classloading: &self.classloading,
        }
    }

    pub fn enable_phase(&mut self, phase: EnablePhase, host: &mut impl PluginHost) -> Vec<Failure> {
        let mut failures = Vec::new();
        for id in self.loaded.clone() {
            let provider = &self.providers[id.0 as usize];
            if provider.source.meta.enable_phase != phase
                || provider.server_status != ProviderStatus::Initialized
            {
                continue;
            }
            let permissions: Vec<_> = provider
                .source
                .meta
                .permissions
                .iter()
                .filter(|permission| self.permissions.get(&permission.name).is_none())
                .cloned()
                .collect();
            match self.permissions.add_all(permissions) {
                Ok(dirty) => {
                    for who in dirty {
                        host.recalculate_permissions(who);
                    }
                }
                Err(error) => {
                    failures.push(failure(id, Operation::Permissions, error));
                    continue;
                }
            }
            failures.extend(self.enable(id, host));
        }
        failures
    }

    pub fn enable(&mut self, id: ProviderId, host: &mut impl PluginHost) -> Vec<Failure> {
        let mut failures = Vec::new();
        let Some(provider) = usize::try_from(id.0)
            .ok()
            .and_then(|index| self.providers.get(index))
        else {
            return failures;
        };
        let Some(instance) = provider
            .instance
            .filter(|_| provider.server_status == ProviderStatus::Initialized)
        else {
            return failures;
        };
        if provider.source.meta.kind() == PluginKind::Spigot
            && let Err(error) = host.register_commands(instance, &provider.source.meta)
        {
            failures.push(failure(id, Operation::Commands, error));
            return failures;
        }
        let context = self.context(provider, Entrypoint::Plugin);
        let result = host.set_enabled(instance, true, &context);
        let _ = self.lifecycle.lock(context.owner);
        self.providers[id.0 as usize].server_status = ProviderStatus::Enabled;
        if let Err(error) = result {
            failures.push(failure(id, Operation::Enable, error));
            failures.extend(self.disable(id, host, false));
        } else {
            record(
                &mut failures,
                id,
                Operation::Notification,
                host.notify(instance, PluginNotification::Enabled),
            );
            host.bake_listeners();
        }
        failures
    }

    pub fn disable(
        &mut self,
        id: ProviderId,
        host: &mut impl PluginHost,
        stopping: bool,
    ) -> Vec<Failure> {
        let mut failures = Vec::new();
        let Some(provider) = usize::try_from(id.0)
            .ok()
            .and_then(|index| self.providers.get(index))
        else {
            return failures;
        };
        let Some(instance) = provider
            .instance
            .filter(|_| provider.server_status == ProviderStatus::Enabled)
        else {
            return failures;
        };
        let context = self.context(provider, Entrypoint::Plugin);
        record(
            &mut failures,
            id,
            Operation::Notification,
            host.notify(instance, PluginNotification::Disabling),
        );
        record(
            &mut failures,
            id,
            Operation::Disable,
            host.set_enabled(instance, false, &context),
        );
        record(
            &mut failures,
            id,
            Operation::Cleanup(Cleanup::FlushLogs),
            host.cleanup(instance, Cleanup::FlushLogs),
        );
        self.providers[id.0 as usize].server_status = ProviderStatus::Disabled;
        self.release_loader(id, host, &mut failures);
        for step in [
            Cleanup::GlobalTasks,
            Cleanup::AsyncTasks,
            Cleanup::Services,
            Cleanup::Listeners,
            Cleanup::Channels,
            Cleanup::ChunkTickets,
        ] {
            if step == Cleanup::Channels {
                let _ = self.lifecycle.unregister(id);
            }
            if step != Cleanup::ChunkTickets || !stopping {
                record(
                    &mut failures,
                    id,
                    Operation::Cleanup(step),
                    host.cleanup(instance, step),
                );
            }
        }
        failures
    }

    pub fn shutdown(&mut self, host: &mut impl PluginHost, stopping: bool) -> Vec<Failure> {
        let mut failures = Vec::new();
        for id in self.loaded.clone().into_iter().rev() {
            failures.extend(self.disable(id, host, stopping));
        }
        for index in (self.first_provider..self.providers.len()).rev() {
            let id = self.providers[index].id;
            let _ = self.lifecycle.unregister(id);
            self.release_loader(id, host, &mut failures);
            let provider = &mut self.providers[index];
            if let Some(instance) = provider.instance.take() {
                host.release_plugin(instance);
                provider.server_status = ProviderStatus::Disabled;
            }
        }
        self.loaded.clear();
        self.dependencies = DependencyContext::default();
        self.launch = Launch::Stopped;
        failures
    }

    pub fn reset_for_reload(
        &mut self,
        host: &mut impl PluginHost,
    ) -> Result<Vec<Failure>, RegistryError> {
        if self.lifecycle.blocks_reloading() {
            return Err(RegistryError::ReloadBlocked);
        }
        let failures = self.shutdown(host, false);
        self.permissions.clear();
        self.first_provider = self.providers.len();
        self.launch = Launch::Registration;
        Ok(failures)
    }

    fn release_loader(
        &mut self,
        id: ProviderId,
        host: &mut impl PluginHost,
        failures: &mut Vec<Failure>,
    ) {
        let provider = &mut self.providers[id.0 as usize];
        if let Some(bootstrap) = provider.bootstrap.take() {
            host.release_bootstrap(bootstrap);
        }
        if let Some(loader) = provider.loader.take() {
            record(failures, id, Operation::Close, host.close_loader(loader));
            self.classloading.unregister(loader);
        }
    }
}

fn failure(provider: ProviderId, operation: Operation, error: impl std::fmt::Display) -> Failure {
    Failure {
        provider,
        operation,
        message: error.to_string(),
    }
}

fn record(
    failures: &mut Vec<Failure>,
    id: ProviderId,
    operation: Operation,
    result: Result<(), impl std::fmt::Display>,
) {
    if let Err(error) = result {
        failures.push(failure(id, operation, error));
    }
}

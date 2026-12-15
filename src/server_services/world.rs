//! Registry layers and ordered server datapack loading.

use super::{
    core::ServiceError,
    functions::{ReloadDiagnostic, ServerFunctionLibrary},
    permissions::PermissionSet,
};
use crate::command_exec::{functions::FunctionCompiler, tasks::ExecutionSource};
use crate::packs::{
    PackType, ResourceId,
    repository::{PackRepository, PackSource},
    resources::{CloseableResourceManager, MultiPackResourceManager, ResourceManager},
};
use std::{collections::BTreeSet, io, sync::Arc};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegistryLayer {
    Static,
    World,
    Dimensions,
    Reloadable,
}
impl RegistryLayer {
    pub const VALUES: [Self; 4] = [
        Self::Static,
        Self::World,
        Self::Dimensions,
        Self::Reloadable,
    ];

    pub fn create_registry_access<R>(static_access: R) -> LayeredRegistryAccess<R> {
        LayeredRegistryAccess([Some(static_access), None, None, None])
    }
}

pub struct LayeredRegistryAccess<R>([Option<R>; 4]);
impl<R> LayeredRegistryAccess<R> {
    pub fn layer(&self, layer: RegistryLayer) -> Option<&R> {
        self.0[layer as usize].as_ref()
    }

    pub fn access_for_loading(&self, layer: RegistryLayer) -> impl Iterator<Item = &R> {
        self.0[..layer as usize].iter().flatten()
    }

    pub fn composite_access(&self) -> impl Iterator<Item = &R> {
        self.0.iter().flatten()
    }

    pub fn replace_from(
        &mut self,
        layer: RegistryLayer,
        replacements: impl IntoIterator<Item = R>,
    ) -> io::Result<()> {
        let remaining = &mut self.0[layer as usize..];
        let mut replacements = replacements.into_iter();
        let values: Vec<_> = replacements.by_ref().take(remaining.len()).collect();
        if replacements.next().is_some() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "too many replacement registry layers",
            ));
        }
        for (slot, value) in remaining.iter_mut().zip(
            values
                .into_iter()
                .map(Some)
                .chain(std::iter::repeat_with(|| None)),
        ) {
            *slot = value;
        }
        Ok(())
    }
}

#[derive(Clone, Default)]
pub struct WorldDataConfiguration {
    pub enabled_packs: Vec<String>,
    pub disabled_packs: Vec<String>,
    pub enabled_features: BTreeSet<ResourceId>,
}

pub struct PackConfig<'a> {
    pub pack_repository: &'a mut PackRepository,
    pub initial_data_config: WorldDataConfiguration,
    pub all_features: BTreeSet<ResourceId>,
    pub safe_mode: bool,
    pub init_mode: bool,
}

impl PackConfig<'_> {
    pub fn create_resource_manager(
        self,
    ) -> io::Result<(WorldDataConfiguration, MultiPackResourceManager)> {
        let Self {
            pack_repository: repository,
            initial_data_config: config,
            all_features,
            safe_mode,
            init_mode,
        } = self;
        let empty = BTreeSet::new();
        let forced = if init_mode {
            &empty
        } else {
            &config.enabled_features
        };
        let allowed = if init_mode {
            &all_features
        } else {
            &config.enabled_features
        };
        repository.reload(true);
        let mut selected = Vec::new();
        if !safe_mode {
            for name in &config.enabled_packs {
                if repository.is_available(name) && !selected.contains(name) {
                    selected.push(name.clone());
                }
            }
            for pack in repository.available_packs() {
                let name = pack.id();
                if config
                    .disabled_packs
                    .iter()
                    .any(|disabled| disabled == name)
                {
                    continue;
                }
                if let Some(i) = selected.iter().position(|id| id == name) {
                    if !pack.requested_features().is_subset(allowed) {
                        selected.remove(i);
                    }
                } else if pack.source().should_add_automatically()
                    && pack.requested_features().is_subset(allowed)
                {
                    selected.push(name.to_owned());
                }
            }
        }
        if selected.is_empty() {
            selected.push("vanilla".into());
        }
        repository.set_selected(selected.iter().map(String::as_str), true);

        let provided = repository.requested_feature_flags();
        let mut missing: BTreeSet<_> = forced.difference(&provided).cloned().collect();
        if !missing.is_empty() {
            let mut selected: Vec<_> = repository.selected_ids().map(str::to_owned).collect();
            for pack in repository
                .available_packs()
                .filter(|pack| pack.source() == PackSource::Feature)
            {
                let features = pack.requested_features();
                if !features.is_disjoint(&missing) && features.is_subset(forced) {
                    if selected.iter().any(|id| id == pack.id()) {
                        return Err(io::Error::other(format!(
                            "Tried to force '{}', but it was already enabled",
                            pack.id()
                        )));
                    }
                    selected.push(pack.id().to_owned());
                    missing.retain(|feature| !features.contains(feature));
                }
            }
            repository.set_selected(selected.iter().map(String::as_str), true);
        }
        let config = WorldDataConfiguration {
            enabled_packs: repository.selected_ids().map(str::to_owned).collect(),
            disabled_packs: if safe_mode {
                Vec::new()
            } else {
                repository
                    .available_ids()
                    .filter(|id| !repository.selected_ids().any(|selected| selected == *id))
                    .map(str::to_owned)
                    .collect()
            },
            enabled_features: repository
                .requested_feature_flags()
                .union(forced)
                .cloned()
                .collect(),
        };
        let manager =
            MultiPackResourceManager::new(PackType::ServerData, repository.open_all_selected()?);
        Ok((config, manager))
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CommandSelection {
    All,
    Dedicated,
    Integrated,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReloadCause {
    Initial,
    Reload,
}

pub struct InitConfig<'a> {
    pub pack_config: PackConfig<'a>,
    pub command_selection: CommandSelection,
    pub function_compilation_permissions: PermissionSet,
}

pub struct DataLoadContext<'a, R> {
    pub resources: &'a dyn ResourceManager,
    pub data_configuration: &'a WorldDataConfiguration,
    pub datapack_world_registries: &'a R,
    pub datapack_dimensions: R,
}
pub struct DataLoadOutput<D, R> {
    pub cookie: D,
    pub final_dimensions: R,
}

pub trait WorldResourceHost {
    type Registries;
    type PendingTags;
    type PendingComponents;
    type Commands;
    type Recipes;
    type Advancements;
    type CommandSource: ExecutionSource;

    fn static_access(&mut self) -> Self::Registries;
    fn load_static_tags(
        &mut self,
        resources: &dyn ResourceManager,
        registry: &Self::Registries,
        cause: ReloadCause,
    ) -> Result<Self::PendingTags, ServiceError>;
    fn load_world_registries(
        &mut self,
        resources: &dyn ResourceManager,
        registry: &Self::Registries,
        tags: &Self::PendingTags,
        cause: ReloadCause,
    ) -> Result<Self::Registries, ServiceError>;
    fn load_dimensions(
        &mut self,
        resources: &dyn ResourceManager,
        layers: &LayeredRegistryAccess<Self::Registries>,
        tags: &Self::PendingTags,
        cause: ReloadCause,
    ) -> Result<Self::Registries, ServiceError>;
    fn load_reloadable_registries(
        &mut self,
        resources: &dyn ResourceManager,
        layers: &LayeredRegistryAccess<Self::Registries>,
        tags: &Self::PendingTags,
        cause: ReloadCause,
    ) -> Result<Self::Registries, ServiceError>;
    fn build_pending_components(
        &mut self,
        layers: &LayeredRegistryAccess<Self::Registries>,
        tags: &Self::PendingTags,
    ) -> Result<Self::PendingComponents, ServiceError>;
    fn build_commands(
        &mut self,
        layers: &LayeredRegistryAccess<Self::Registries>,
        tags: &Self::PendingTags,
        features: &BTreeSet<ResourceId>,
        selection: CommandSelection,
    ) -> Result<Self::Commands, ServiceError>;
    fn build_recipes(
        &mut self,
        layers: &LayeredRegistryAccess<Self::Registries>,
        tags: &Self::PendingTags,
    ) -> Result<Self::Recipes, ServiceError>;
    fn build_advancements(
        &mut self,
        layers: &LayeredRegistryAccess<Self::Registries>,
        tags: &Self::PendingTags,
    ) -> Result<Self::Advancements, ServiceError>;
    fn register_commands(
        &mut self,
        commands: &mut Self::Commands,
        cause: ReloadCause,
    ) -> Result<(), ServiceError>;
    fn apply_static_tags(&mut self, tags: Self::PendingTags);
    fn apply_components(&mut self, components: Self::PendingComponents);
}

pub struct ReloadableServerResources<H: WorldResourceHost> {
    pub commands: H::Commands,
    pub recipes: H::Recipes,
    pub advancements: H::Advancements,
    pub function_library: Arc<ServerFunctionLibrary<H::CommandSource>>,
    pub function_compilation_permissions: PermissionSet,
    pending: Option<(H::PendingTags, H::PendingComponents)>,
}

impl<H: WorldResourceHost> ReloadableServerResources<H> {
    #[expect(
        clippy::too_many_arguments,
        reason = "Keep independent operation inputs explicit in the existing interface"
    )]
    pub fn load_resources(
        host: &mut H,
        resources: &dyn ResourceManager,
        layers: &mut LayeredRegistryAccess<H::Registries>,
        tags: H::PendingTags,
        features: &BTreeSet<ResourceId>,
        selection: CommandSelection,
        function_compilation_permissions: PermissionSet,
        cause: ReloadCause,
    ) -> Result<Self, ServiceError> {
        let reloadable = host.load_reloadable_registries(resources, layers, &tags, cause)?;
        let old = layers.0[RegistryLayer::Reloadable as usize].replace(reloadable);
        let result = (|| {
            let components = host.build_pending_components(layers, &tags)?;
            let recipes = host.build_recipes(layers, &tags)?;
            let mut commands = host.build_commands(layers, &tags, features, selection)?;
            let advancements = host.build_advancements(layers, &tags)?;
            host.register_commands(&mut commands, cause)?;
            Ok(Self {
                commands,
                recipes,
                advancements,
                function_library: Arc::default(),
                function_compilation_permissions,
                pending: Some((tags, components)),
            })
        })();
        if result.is_err() {
            layers.0[RegistryLayer::Reloadable as usize] = old;
        }
        result
    }

    /// Canvas loads functions separately from the initial resource reload listeners.
    pub fn listeners(&self) -> &[Arc<dyn crate::packs::resources::PreparableReloadListener>] {
        &[]
    }

    pub fn reload_functions(
        &mut self,
        resources: &dyn ResourceManager,
        compiler: &impl FunctionCompiler<H::CommandSource>,
        make_compilation_source: impl FnOnce(&PermissionSet) -> H::CommandSource,
    ) -> io::Result<Vec<ReloadDiagnostic>> {
        let source = make_compilation_source(&self.function_compilation_permissions);
        let mut library = ServerFunctionLibrary::default();
        let diagnostics = library.reload(resources, compiler, &source)?;
        self.function_library = Arc::new(library);
        Ok(diagnostics)
    }

    pub fn update_components_and_static_registry_tags(&mut self, host: &mut H) {
        if let Some((tags, components)) = self.pending.take() {
            host.apply_static_tags(tags);
            host.apply_components(components);
        }
    }
}

pub struct WorldLoader;
impl WorldLoader {
    pub fn load<H: WorldResourceHost, D, R>(
        host: &mut H,
        config: InitConfig<'_>,
        supply_world_data: impl FnOnce(
            DataLoadContext<'_, H::Registries>,
        )
            -> Result<DataLoadOutput<D, H::Registries>, ServiceError>,
        result_factory: impl FnOnce(WorldStem<H, D>) -> R,
    ) -> Result<R, ServiceError> {
        let (configuration, resources) = config.pack_config.create_resource_manager()?;
        let prepared = (|| {
            let mut registries = RegistryLayer::create_registry_access(host.static_access());
            let initial = registries.layer(RegistryLayer::Static).unwrap();
            let tags = host.load_static_tags(&resources, initial, ReloadCause::Initial)?;
            let world =
                host.load_world_registries(&resources, initial, &tags, ReloadCause::Initial)?;
            registries.replace_from(RegistryLayer::World, [world])?;
            let dimensions =
                host.load_dimensions(&resources, &registries, &tags, ReloadCause::Initial)?;
            let output = supply_world_data(DataLoadContext {
                resources: &resources,
                data_configuration: &configuration,
                datapack_world_registries: registries.layer(RegistryLayer::World).unwrap(),
                datapack_dimensions: dimensions,
            })?;
            registries.replace_from(RegistryLayer::Dimensions, [output.final_dimensions])?;
            let mut data_pack_resources = ReloadableServerResources::load_resources(
                host,
                &resources,
                &mut registries,
                tags,
                &configuration.enabled_features,
                config.command_selection,
                config.function_compilation_permissions,
                ReloadCause::Initial,
            )?;
            data_pack_resources.update_components_and_static_registry_tags(host);
            Ok::<_, ServiceError>((data_pack_resources, registries, output.cookie))
        })();
        let (data_pack_resources, registries, world_data_and_gen_settings) = match prepared {
            Ok(result) => result,
            Err(error) => {
                resources.close();
                return Err(error);
            }
        };
        Ok(result_factory(WorldStem {
            resource_manager: resources,
            data_pack_resources,
            registries,
            world_data_and_gen_settings,
            closed: false,
        }))
    }
}

pub struct WorldStem<H: WorldResourceHost, D> {
    pub resource_manager: MultiPackResourceManager,
    pub data_pack_resources: ReloadableServerResources<H>,
    pub registries: LayeredRegistryAccess<H::Registries>,
    pub world_data_and_gen_settings: D,
    closed: bool,
}

impl<H: WorldResourceHost, D> WorldStem<H, D> {
    pub fn close(&mut self) {
        if !std::mem::replace(&mut self.closed, true) {
            self.resource_manager.close();
        }
    }
}
impl<H: WorldResourceHost, D> Drop for WorldStem<H, D> {
    fn drop(&mut self) {
        self.close();
    }
}

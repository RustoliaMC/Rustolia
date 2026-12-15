# Pinned source coverage

Canvas `0cb80d2cc5bbbf1d3c9eb4cbd5052cc912f0437f` assembles Paper
`1f0289c0fb4ee09305f07053638e58b2a015975c` for Minecraft 26.3. The inventory
contains 93 unmapped paths under
`paper-server/src/main/java/io/papermc/paper/plugin/`. The two partial rows,
`manager/PaperPluginManagerImpl.java` and
`provider/type/spigot/SpigotPluginProvider.java`, were also read to check
entrypoint integration and Spigot dependency and classloader behavior.

The registry accepts descriptors from `DescriptorArchive` and runs startup
and shutdown through `PluginHost`. The adapter owns JAR access, JVM class
definition, package sealing, bytecode compatibility, Java reflection and
Bukkit listener discovery. The classloader policy exposes the lookup order
and classpath visibility to that adapter. `ServerAuthority` routes plugin
queries and intents through the server's owner scheduler.

Modern loading defaults to Paper cycle recovery. The strict policy returns
the cycle before constructing providers. Dependency validation repeats
after removing invalid providers, so a rejected provider or alias cannot
satisfy another plugin's requirement. File discovery and unconstrained graph
ties have deterministic order. Permission traversal terminates on a cycle,
permission batches reject duplicates atomically, and lifecycle dispatch
rejects nested mutation with a typed error.

The assembled Java probe exercised descriptor selection, modern and migrated
dependency metadata, Canvas flags, alias ordering and classpath visibility,
cycle recovery, nested permission defaults, and lifecycle priority and
monitor ordering.

| Java source relative to the package | Rust implementation or host contract |
| --- | --- |
| `PluginInitializerManager.java` | `source.rs`, `storage.rs` |
| `bootstrap/PluginBootstrapContextImpl.java` | `host.rs`, `storage.rs`, `event.rs` |
| `bootstrap/PluginProviderContextImpl.java` | `host.rs`, `storage.rs`, `event.rs` |
| `entrypoint/Entrypoint.java` | `storage.rs`, `host.rs` |
| `entrypoint/EntrypointHandler.java` | `storage.rs`, `host.rs` |
| `entrypoint/LaunchEntryPointHandler.java` | `storage.rs`, `host.rs` |
| `entrypoint/classloader/BytecodeModifyingURLClassLoader.java` | `classloading.rs`, `host.rs` |
| `entrypoint/classloader/ClassloaderBytecodeModifier.java` | `classloading.rs`, `host.rs` |
| `entrypoint/classloader/PaperClassloaderBytecodeModifier.java` | `classloading.rs`, `host.rs` |
| `entrypoint/classloader/PaperPluginClassLoader.java` | `classloading.rs`, `host.rs` |
| `entrypoint/classloader/PaperSimplePluginClassLoader.java` | `classloading.rs`, `host.rs` |
| `entrypoint/classloader/group/DependencyBasedPluginClassLoaderGroup.java` | `classloading.rs`, `host.rs` |
| `entrypoint/classloader/group/GlobalPluginClassLoaderGroup.java` | `classloading.rs`, `host.rs` |
| `entrypoint/classloader/group/LockingClassLoaderGroup.java` | `classloading.rs`, `host.rs` |
| `entrypoint/classloader/group/PaperPluginClassLoaderStorage.java` | `classloading.rs`, `host.rs` |
| `entrypoint/classloader/group/SimpleListPluginClassLoaderGroup.java` | `classloading.rs`, `host.rs` |
| `entrypoint/classloader/group/SingletonPluginClassLoaderGroup.java` | `classloading.rs`, `host.rs` |
| `entrypoint/classloader/group/SpigotPluginClassLoaderGroup.java` | `classloading.rs`, `host.rs` |
| `entrypoint/classloader/group/StaticPluginClassLoaderGroup.java` | `classloading.rs`, `host.rs` |
| `entrypoint/dependency/BootstrapMetaDependencyTree.java` | `dependency.rs`, `storage.rs` |
| `entrypoint/dependency/DependencyContextHolder.java` | `dependency.rs`, `storage.rs` |
| `entrypoint/dependency/GraphDependencyContext.java` | `dependency.rs`, `storage.rs` |
| `entrypoint/dependency/MetaDependencyTree.java` | `dependency.rs`, `storage.rs` |
| `entrypoint/dependency/SimpleMetaDependencyTree.java` | `dependency.rs`, `storage.rs` |
| `entrypoint/strategy/JohnsonSimpleCycles.java` | `dependency.rs`, `storage.rs` |
| `entrypoint/strategy/LegacyPluginLoadingStrategy.java` | `dependency.rs`, `storage.rs` |
| `entrypoint/strategy/PluginGraphCycleException.java` | `dependency.rs`, `storage.rs` |
| `entrypoint/strategy/ProviderConfiguration.java` | `dependency.rs`, `storage.rs` |
| `entrypoint/strategy/ProviderLoadingStrategy.java` | `dependency.rs`, `storage.rs` |
| `entrypoint/strategy/TopographicGraphSorter.java` | `dependency.rs`, `storage.rs` |
| `entrypoint/strategy/modern/LoadOrderTree.java` | `dependency.rs`, `storage.rs` |
| `entrypoint/strategy/modern/ModernPluginLoadingStrategy.java` | `dependency.rs`, `storage.rs` |
| `lifecycle/event/LifecycleEventRunner.java` | `event.rs` |
| `lifecycle/event/PaperLifecycleEvent.java` | `event.rs` |
| `lifecycle/event/PaperLifecycleEventManager.java` | `event.rs` |
| `lifecycle/event/handler/configuration/AbstractLifecycleEventHandlerConfiguration.java` | `event.rs` |
| `lifecycle/event/handler/configuration/MonitorLifecycleEventHandlerConfigurationImpl.java` | `event.rs` |
| `lifecycle/event/handler/configuration/PrioritizedLifecycleEventHandlerConfigurationImpl.java` | `event.rs` |
| `lifecycle/event/registrar/PaperRegistrar.java` | `event.rs` |
| `lifecycle/event/registrar/RegistrarEventImpl.java` | `event.rs` |
| `lifecycle/event/types/AbstractLifecycleEventType.java` | `event.rs` |
| `lifecycle/event/types/LifecycleEventTypeProviderImpl.java` | `event.rs` |
| `lifecycle/event/types/MonitorableLifecycleEventType.java` | `event.rs` |
| `lifecycle/event/types/OwnerAwareLifecycleEvent.java` | `event.rs` |
| `lifecycle/event/types/PaperTagEventTypeProvider.java` | `event.rs` |
| `lifecycle/event/types/PrioritizableLifecycleEventType.java` | `event.rs` |
| `loader/PaperClasspathBuilder.java` | `host.rs` |
| `loader/library/PaperLibraryStore.java` | `host.rs` |
| `manager/DummyBukkitPluginLoader.java` | `source.rs`, `storage.rs`, `event.rs` |
| `manager/MultiRuntimePluginProviderStorage.java` | `storage.rs`, `host.rs` |
| `manager/NormalPaperPermissionManager.java` | `permission.rs`, `host.rs` |
| `manager/PaperEventManager.java` | `event.rs`, `host.rs` |
| `manager/PaperPermissionManager.java` | `permission.rs`, `host.rs` |
| `manager/PaperPluginInstanceManager.java` | `storage.rs`, `host.rs` |
| `manager/RuntimePluginEntrypointHandler.java` | `storage.rs`, `host.rs` |
| `manager/SingularRuntimePluginProviderStorage.java` | `storage.rs`, `host.rs` |
| `manager/StupidSPMPermissionManagerWrapper.java` | `permission.rs`, `host.rs` |
| `provider/PluginProvider.java` | `storage.rs`, `host.rs` |
| `provider/ProviderStatus.java` | `storage.rs`, `host.rs` |
| `provider/ProviderStatusHolder.java` | `storage.rs`, `host.rs` |
| `provider/configuration/FlattenedResolver.java` | `metadata.rs`, `permission.rs` |
| `provider/configuration/LegacyPaperMeta.java` | `metadata.rs`, `permission.rs` |
| `provider/configuration/LoadOrderConfiguration.java` | `dependency.rs`, `storage.rs` |
| `provider/configuration/PaperPluginMeta.java` | `metadata.rs`, `permission.rs` |
| `provider/configuration/serializer/ImmutableCollectionSerializer.java` | `metadata.rs`, `permission.rs` |
| `provider/configuration/serializer/ImmutableListSerializer.java` | `metadata.rs`, `permission.rs` |
| `provider/configuration/serializer/PermissionConfigurationSerializer.java` | `metadata.rs`, `permission.rs` |
| `provider/configuration/serializer/constraints/PluginConfigConstraints.java` | `metadata.rs`, `permission.rs` |
| `provider/configuration/type/DependencyConfiguration.java` | `metadata.rs`, `permission.rs` |
| `provider/configuration/type/LoadConfiguration.java` | `metadata.rs`, `permission.rs` |
| `provider/configuration/type/PermissionConfiguration.java` | `metadata.rs`, `permission.rs` |
| `provider/configuration/type/PluginDependencyLifeCycle.java` | `metadata.rs`, `permission.rs` |
| `provider/source/DirectoryProviderSource.java` | `source.rs`, `storage.rs` |
| `provider/source/FileArrayProviderSource.java` | `source.rs`, `storage.rs` |
| `provider/source/FileProviderSource.java` | `source.rs`, `storage.rs` |
| `provider/source/PluginFlagProviderSource.java` | `source.rs`, `storage.rs` |
| `provider/source/ProviderSource.java` | `source.rs`, `storage.rs` |
| `provider/type/PluginFileType.java` | `metadata.rs`, `source.rs`, `storage.rs` |
| `provider/type/PluginTypeFactory.java` | `storage.rs`, `host.rs` |
| `provider/type/paper/PaperBootstrapOrderConfiguration.java` | `dependency.rs`, `storage.rs` |
| `provider/type/paper/PaperLoadOrderConfiguration.java` | `dependency.rs`, `storage.rs` |
| `provider/type/paper/PaperPluginParent.java` | `storage.rs`, `host.rs` |
| `provider/type/paper/PaperPluginProviderFactory.java` | `storage.rs`, `host.rs` |
| `provider/type/spigot/SpigotLoadOrderConfiguration.java` | `dependency.rs`, `storage.rs` |
| `provider/type/spigot/SpigotPluginProviderFactory.java` | `storage.rs`, `host.rs` |
| `storage/BootstrapProviderStorage.java` | `storage.rs`, `host.rs` |
| `storage/ConfiguredProviderStorage.java` | `storage.rs`, `host.rs` |
| `storage/ProviderStorage.java` | `storage.rs`, `host.rs` |
| `storage/ServerPluginProviderStorage.java` | `storage.rs`, `host.rs` |
| `storage/SimpleProviderStorage.java` | `storage.rs`, `host.rs` |
| `storage/package-info.java` | `storage.rs`, `host.rs` |
| `util/EntrypointUtil.java` | `source.rs`, `storage.rs` |
| `util/NamespaceChecker.java` | `metadata.rs`, `classloading.rs` |

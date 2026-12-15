# Paper 26.3 source coverage

The inventory contains 44 plugin, 30 command, and 19 data component entries.
Paths in the table are relative to `paper-api/src/main/java/io/papermc/paper/`.
Canvas `0cb80d2cc5bbbf1d3c9eb4cbd5052cc912f0437f` pins Paper
`1f0289c0fb4ee09305f07053638e58b2a015975c`. Its region-threading patch
adds `isFoliaSupported()` to `PluginMeta`.

Package declarations map to module and type boundaries. Rust references and
`Option` express nullability. Java services map to explicit provider traits
or native Rust factories. The host supplies vanilla argument parsing, world
queries, signatures, Adventure rendering, profile resolution, JVM class
loading, and Maven graph resolution.

The module also contains the requested companion contracts already mapped in
the inventory, including the source stack, position and selector resolvers,
valued and non-valued component types, and additional item views and builders.
`MAP_POST_PROCESSING` is the sole transient component exposed by the pinned
catalog. `MapItemColor` is a compatibility view outside that catalog.

| Java source | Rust module |
| --- | --- |
| `command/CommandBlockHolder.java` | [`command/mod.rs`](command/mod.rs) |
| `command/brigadier/BasicCommand.java` | [`command/mod.rs`](command/mod.rs) |
| `command/brigadier/CommandRegistrationFlag.java` | [`command/dispatcher.rs`](command/dispatcher.rs) |
| `command/brigadier/Commands.java` | [`command/dispatcher.rs`](command/dispatcher.rs) |
| `command/brigadier/MessageComponentSerializer.java` | [`command/mod.rs`](command/mod.rs) |
| `command/brigadier/argument/ArgumentTypes.java` | [`command/arguments.rs`](command/arguments.rs) |
| `command/brigadier/argument/CustomArgumentType.java` | [`command/arguments.rs`](command/arguments.rs) |
| `command/brigadier/argument/RegistryArgumentExtractor.java` | [`command/arguments.rs`](command/arguments.rs) |
| `command/brigadier/argument/SignedMessageResolver.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/VanillaArgumentProvider.java` | [`command/arguments.rs`](command/arguments.rs) |
| `command/brigadier/argument/package-info.java` | [`command/arguments.rs`](command/arguments.rs) |
| `command/brigadier/argument/position/ColumnBlockPosition.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/position/ColumnFinePosition.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/position/package-info.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/predicate/BlockInWorldPredicate.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/predicate/ItemStackPredicate.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/predicate/package-info.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/range/DoubleRangeProvider.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/range/IntegerRangeProvider.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/range/RangeProvider.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/range/package-info.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/resolvers/AngleResolver.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/resolvers/ArgumentResolver.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/resolvers/ColumnFinePositionResolver.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/resolvers/PlayerProfileListResolver.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/resolvers/package-info.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/resolvers/selector/SelectorArgumentResolver.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/argument/resolvers/selector/package-info.java` | [`command/resolvers.rs`](command/resolvers.rs) |
| `command/brigadier/package-info.java` | [`command/mod.rs`](command/mod.rs) |
| `command/package-info.java` | [`command/mod.rs`](command/mod.rs) |
| `datacomponent/BuildableDataComponent.java` | [`datacomponent/mod.rs`](datacomponent/mod.rs) |
| `datacomponent/DataComponentBuilder.java` | [`datacomponent/mod.rs`](datacomponent/mod.rs) |
| `datacomponent/DataComponentTypes.java` | [`datacomponent/types.rs`](datacomponent/types.rs) |
| `datacomponent/item/BlockItemDataProperties.java` | [`datacomponent/item.rs`](datacomponent/item.rs) |
| `datacomponent/item/ItemArmorTrim.java` | [`datacomponent/item.rs`](datacomponent/item.rs) |
| `datacomponent/item/ItemComponentTypesBridge.java` | [`datacomponent/mod.rs`](datacomponent/mod.rs) |
| `datacomponent/item/SwingAnimation.java` | [`datacomponent/combat.rs`](datacomponent/combat.rs) |
| `datacomponent/item/attribute/AttributeModifierDisplay.java` | [`datacomponent/combat.rs`](datacomponent/combat.rs) |
| `datacomponent/item/attribute/AttributeModifierDisplayBridge.java` | [`datacomponent/combat.rs`](datacomponent/combat.rs) |
| `datacomponent/item/attribute/package-info.java` | [`datacomponent/combat.rs`](datacomponent/combat.rs) |
| `datacomponent/item/blocksattacks/BlocksAttacksBridge.java` | [`datacomponent/combat.rs`](datacomponent/combat.rs) |
| `datacomponent/item/blocksattacks/DamageReduction.java` | [`datacomponent/combat.rs`](datacomponent/combat.rs) |
| `datacomponent/item/blocksattacks/ItemDamageFunction.java` | [`datacomponent/combat.rs`](datacomponent/combat.rs) |
| `datacomponent/item/blocksattacks/package-info.java` | [`datacomponent/combat.rs`](datacomponent/combat.rs) |
| `datacomponent/item/consumable/ConsumableTypesBridge.java` | [`datacomponent/consumable.rs`](datacomponent/consumable.rs) |
| `datacomponent/item/consumable/ConsumeEffect.java` | [`datacomponent/consumable.rs`](datacomponent/consumable.rs) |
| `datacomponent/item/consumable/ItemUseAnimation.java` | [`datacomponent/consumable.rs`](datacomponent/consumable.rs) |
| `datacomponent/item/consumable/package-info.java` | [`datacomponent/consumable.rs`](datacomponent/consumable.rs) |
| `datacomponent/item/package-info.java` | [`datacomponent/mod.rs`](datacomponent/mod.rs) |
| `plugin/PermissionManager.java` | [`plugin/permission.rs`](plugin/permission.rs) |
| `plugin/bootstrap/BootstrapContext.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/bootstrap/PluginBootstrap.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/bootstrap/PluginProviderContext.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/bootstrap/package-info.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/configuration/PluginMeta.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/configuration/package-info.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/lifecycle/event/LifecycleEvent.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/LifecycleEventManager.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/LifecycleEventOwner.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/handler/LifecycleEventHandler.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/handler/configuration/LifecycleEventHandlerConfiguration.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/handler/configuration/MonitorLifecycleEventHandlerConfiguration.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/handler/configuration/PrioritizedLifecycleEventHandlerConfiguration.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/handler/configuration/package-info.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/handler/package-info.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/package-info.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/registrar/Registrar.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/registrar/RegistrarEvent.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/registrar/ReloadableRegistrarEvent.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/registrar/package-info.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/types/LifecycleEventType.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/types/LifecycleEventTypeProvider.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/types/LifecycleEvents.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/types/TagEventTypeProvider.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/lifecycle/event/types/package-info.java` | [`plugin/lifecycle.rs`](plugin/lifecycle.rs) |
| `plugin/loader/PluginClasspathBuilder.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/loader/PluginLoader.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/loader/library/ClassPathLibrary.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/loader/library/LibraryLoadingException.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/loader/library/LibraryStore.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/loader/library/impl/JarLibrary.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/loader/library/impl/MavenLibraryResolver.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/loader/library/impl/package-info.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/loader/library/package-info.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/loader/package-info.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/package-info.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/provider/classloader/ClassLoaderAccess.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/provider/classloader/PaperClassLoaderStorageAccess.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/provider/classloader/PluginClassLoaderGroup.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/provider/entrypoint/DependencyContext.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/provider/entrypoint/package-info.java` | [`plugin/loader.rs`](plugin/loader.rs) |
| `plugin/provider/util/ProviderUtil.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/provider/util/package-info.java` | [`plugin/mod.rs`](plugin/mod.rs) |

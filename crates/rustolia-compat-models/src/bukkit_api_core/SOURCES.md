# Bukkit API core source coverage

The source paths below are relative to `paper-api/src/main/java/org/bukkit/`.
The inventory contains 32 unmapped root files, 32 unmapped utility files, and
30 unmapped plugin files in these packages. The references are Canvas
`0cb80d2cc5bbbf1d3c9eb4cbd5052cc912f0437f` and Paper
`1f0289c0fb4ee09305f07053638e58b2a015975c`.

Package descriptors correspond to Rust module boundaries. The Rust server,
world, classloader, and library-loader traits expose host operations. The
object stream implementation uses JSON records with Bukkit configuration
aliases. Reading or writing the JVM object serialization format requires a
Java host adapter.

| Java source | Rust file |
| --- | --- |
| `BanEntry.java` | [`contracts.rs`](contracts.rs) |
| `BanList.java` | [`contracts.rs`](contracts.rs) |
| `BlockChangeDelegate.java` | [`contracts.rs`](contracts.rs) |
| `ChatColor.java` | [`util/text.rs`](util/text.rs) |
| `ChunkSnapshot.java` | [`contracts.rs`](contracts.rs) |
| `CoalType.java` | [`catalog.rs`](catalog.rs) |
| `CropState.java` | [`catalog.rs`](catalog.rs) |
| `FeatureFlag.java` | [`contracts.rs`](contracts.rs) |
| `FeatureFlagImpl.java` | [`contracts.rs`](contracts.rs) |
| `FireworkEffect.java` | [`color.rs`](color.rs) |
| `Fluid.java` | [`catalog.rs`](catalog.rs) |
| `FluidCollisionMode.java` | [`catalog.rs`](catalog.rs) |
| `GrassSpecies.java` | [`catalog.rs`](catalog.rs) |
| `HeightMap.java` | [`catalog.rs`](catalog.rs) |
| `MinecraftExperimental.java` | [`contracts.rs`](contracts.rs) |
| `MusicInstrument.java` | [`catalog.rs`](catalog.rs) |
| `Nameable.java` | [`contracts.rs`](contracts.rs) |
| `NetherWartsState.java` | [`catalog.rs`](catalog.rs) |
| `RegionAccessor.java` | [`contracts.rs`](contracts.rs) |
| `SandstoneType.java` | [`catalog.rs`](catalog.rs) |
| `ServerTickManager.java` | [`contracts.rs`](contracts.rs) |
| `SkullType.java` | [`catalog.rs`](catalog.rs) |
| `SoundGroup.java` | [`contracts.rs`](contracts.rs) |
| `StructureType.java` | [`catalog.rs`](catalog.rs) |
| `TreeSpecies.java` | [`catalog.rs`](catalog.rs) |
| `UndefinedNullability.java` | [`contracts.rs`](contracts.rs) |
| `UnsafeValues.java` | [`contracts.rs`](contracts.rs) |
| `Utility.java` | [`contracts.rs`](contracts.rs) |
| `Warning.java` | [`contracts.rs`](contracts.rs) |
| `WorldCreator.java` | [`contracts.rs`](contracts.rs) |
| `WorldType.java` | [`catalog.rs`](catalog.rs) |
| `package-info.java` | [`mod.rs`](mod.rs) |
| `plugin/AuthorNagException.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/EventExecutor.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/InvalidDescriptionException.java` | [`plugin/description.rs`](plugin/description.rs) |
| `plugin/InvalidPluginException.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/PluginAwareness.java` | [`plugin/description.rs`](plugin/description.rs) |
| `plugin/PluginBase.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/PluginDescriptionFile.java` | [`plugin/description.rs`](plugin/description.rs) |
| `plugin/PluginDescriptionResolver.java` | [`plugin/description.rs`](plugin/description.rs) |
| `plugin/PluginLoader.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/PluginLogger.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/RegisteredListener.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/SimplePluginManager.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/SimpleServicesManager.java` | [`plugin/services.rs`](plugin/services.rs) |
| `plugin/TimedRegisteredListener.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/UnknownDependencyException.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `plugin/java/JavaPluginLoader.java` | [`plugin/java.rs`](plugin/java.rs) |
| `plugin/java/LibraryLoader.java` | [`plugin/java.rs`](plugin/java.rs) |
| `plugin/java/PluginClassLoader.java` | [`plugin/java.rs`](plugin/java.rs) |
| `plugin/java/package-info.java` | [`plugin/java.rs`](plugin/java.rs) |
| `plugin/messaging/ChannelNameTooLongException.java` | [`plugin/messaging.rs`](plugin/messaging.rs) |
| `plugin/messaging/ChannelNotRegisteredException.java` | [`plugin/messaging.rs`](plugin/messaging.rs) |
| `plugin/messaging/MessageTooLargeException.java` | [`plugin/messaging.rs`](plugin/messaging.rs) |
| `plugin/messaging/Messenger.java` | [`plugin/messaging.rs`](plugin/messaging.rs) |
| `plugin/messaging/PluginChannelDirection.java` | [`plugin/messaging.rs`](plugin/messaging.rs) |
| `plugin/messaging/PluginMessageListener.java` | [`plugin/messaging.rs`](plugin/messaging.rs) |
| `plugin/messaging/PluginMessageListenerRegistration.java` | [`plugin/messaging.rs`](plugin/messaging.rs) |
| `plugin/messaging/PluginMessageRecipient.java` | [`plugin/messaging.rs`](plugin/messaging.rs) |
| `plugin/messaging/ReservedChannelException.java` | [`plugin/messaging.rs`](plugin/messaging.rs) |
| `plugin/messaging/package-info.java` | [`plugin/messaging.rs`](plugin/messaging.rs) |
| `plugin/package-info.java` | [`plugin/mod.rs`](plugin/mod.rs) |
| `util/BiomeSearchResult.java` | [`util/support.rs`](util/support.rs) |
| `util/BlockIterator.java` | [`util/support.rs`](util/support.rs) |
| `util/BlockTransformer.java` | [`util/support.rs`](util/support.rs) |
| `util/BlockVector.java` | [`util/geometry.rs`](util/geometry.rs) |
| `util/CachedServerIcon.java` | [`util/support.rs`](util/support.rs) |
| `util/ChatPaginator.java` | [`util/text.rs`](util/text.rs) |
| `util/Consumer.java` | [`util/support.rs`](util/support.rs) |
| `util/EntityTransformer.java` | [`util/support.rs`](util/support.rs) |
| `util/EulerAngle.java` | [`util/geometry.rs`](util/geometry.rs) |
| `util/FileUtil.java` | [`util/support.rs`](util/support.rs) |
| `util/NumberConversions.java` | [`util/mod.rs`](util/mod.rs) |
| `util/OldEnum.java` | [`util/support.rs`](util/support.rs) |
| `util/RayTraceResult.java` | [`util/geometry.rs`](util/geometry.rs) |
| `util/StringUtil.java` | [`util/text.rs`](util/text.rs) |
| `util/StructureSearchResult.java` | [`util/support.rs`](util/support.rs) |
| `util/Transformation.java` | [`util/geometry.rs`](util/geometry.rs) |
| `util/VoxelShape.java` | [`util/geometry.rs`](util/geometry.rs) |
| `util/io/BukkitObjectInputStream.java` | [`util/io.rs`](util/io.rs) |
| `util/io/BukkitObjectOutputStream.java` | [`util/io.rs`](util/io.rs) |
| `util/io/Wrapper.java` | [`util/io.rs`](util/io.rs) |
| `util/io/package-info.java` | [`util/io.rs`](util/io.rs) |
| `util/noise/NoiseGenerator.java` | [`util/noise.rs`](util/noise.rs) |
| `util/noise/OctaveGenerator.java` | [`util/noise.rs`](util/noise.rs) |
| `util/noise/PerlinNoiseGenerator.java` | [`util/noise.rs`](util/noise.rs) |
| `util/noise/PerlinOctaveGenerator.java` | [`util/noise.rs`](util/noise.rs) |
| `util/noise/SimplexNoiseGenerator.java` | [`util/noise.rs`](util/noise.rs) |
| `util/noise/SimplexOctaveGenerator.java` | [`util/noise.rs`](util/noise.rs) |
| `util/noise/package-info.java` | [`util/noise.rs`](util/noise.rs) |
| `util/package-info.java` | [`util/mod.rs`](util/mod.rs) |
| `util/permissions/BroadcastPermissions.java` | [`util/permissions.rs`](util/permissions.rs) |
| `util/permissions/CommandPermissions.java` | [`util/permissions.rs`](util/permissions.rs) |
| `util/permissions/package-info.java` | [`util/permissions.rs`](util/permissions.rs) |

## Additional named APIs

The request also names sources already marked partial in the inventory.
`catalog.rs` and `catalog_data.rs` cover the built-in keys and registry
operations. `color.rs`, `key.rs`, `location.rs`, `note.rs`, `border.rs`,
and `contracts.rs` hold the root values and host contracts. The additional
geometry, plugin lifecycle, services, and messaging APIs live in
`util/geometry.rs`, `plugin/mod.rs`, `plugin/services.rs`, and
`plugin/messaging.rs`.

The tests use outputs measured by compiling and running the pinned Java sources for vector
rotation, slab intersections, location direction, dye mixing, note
construction, legacy colors, pagination, seeded Perlin and simplex noise,
plugin descriptor parsing, and channel validation. Service registration
also follows the descending comparator and equal-midpoint insertion in the
pinned Java source.

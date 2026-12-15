# Paper runtime source map

Canvas `0cb80d2c` pins Paper `1f0289c0fb4ee09305f07053638e58b2a015975c` and Minecraft `26.3`. The inventory contains 113 matching `unmapped` Java files. `util/MCUtil.java` is marked `partial` and is included below because the task explicitly calls for its math and collections. Paths are relative to `paper-server/src/main/java/io/papermc/paper/`.

| Java source | Rust file | Scope |
| --- | --- | --- |
| `PaperBootstrap.java` | [`bridge.rs`](bridge.rs) |  |
| `PaperServerInternalAPIBridge.java` | [`bridge.rs`](bridge.rs) | Rust bridge policies and handle contracts. Native registry-backed defaults, component codecs, and plugin lifecycle dispatch use host services. |
| `ServerBuildInfoImpl.java` | [`build_info.rs`](build_info.rs) |  |
| `SparksFly.java` | [`bridge.rs`](bridge.rs) |  |
| `advancement/PaperAdvancementDisplay.java` | [`advancement.rs`](advancement.rs) |  |
| `antixray/BitStorageReader.java` | [`antixray.rs`](antixray.rs) |  |
| `antixray/BitStorageWriter.java` | [`antixray.rs`](antixray.rs) |  |
| `antixray/ChunkPacketBlockController.java` | [`antixray.rs`](antixray.rs) |  |
| `antixray/ChunkPacketBlockControllerAntiXray.java` | [`antixray.rs`](antixray.rs) |  |
| `antixray/ChunkPacketInfo.java` | [`antixray.rs`](antixray.rs) |  |
| `antixray/ChunkPacketInfoAntiXray.java` | [`antixray.rs`](antixray.rs) |  |
| `attribute/UnmodifiableAttributeInstance.java` | [`bridge.rs`](bridge.rs) |  |
| `attribute/UnmodifiableAttributeMap.java` | [`bridge.rs`](bridge.rs) |  |
| `block/bed/BedEnterActionBridgeImpl.java` | [`block.rs`](block.rs) |  |
| `block/bed/BedEnterProblemImpl.java` | [`block.rs`](block.rs) |  |
| `block/fluid/PaperFluidData.java` | [`block.rs`](block.rs) |  |
| `block/fluid/package-info.java` | [`block.rs`](block.rs) | Package nullability is represented by Rust types. |
| `block/fluid/type/PaperFallingFluidData.java` | [`block.rs`](block.rs) |  |
| `block/fluid/type/PaperFlowingFluidData.java` | [`block.rs`](block.rs) |  |
| `block/pot/PaperPotPatternType.java` | [`block.rs`](block.rs) |  |
| `brigadier/NullCommandSender.java` | [`bridge.rs`](bridge.rs) |  |
| `brigadier/TagParseCommandSyntaxException.java` | [`bridge.rs`](bridge.rs) |  |
| `commands/DelegatingCommandSource.java` | [`bridge.rs`](bridge.rs) |  |
| `commands/FeedbackForwardingSender.java` | [`bridge.rs`](bridge.rs) |  |
| `commands/PaperCommandBlockHolder.java` | [`bridge.rs`](bridge.rs) |  |
| `connection/DisconnectionReason.java` | [`connection.rs`](connection.rs) |  |
| `connection/HorriblePlayerLoginEventHack.java` | [`connection.rs`](connection.rs) | Player reuse and decision overrides. The Rust host supplies event dispatch. |
| `connection/PaperConfigurationTask.java` | [`connection.rs`](connection.rs) |  |
| `connection/PaperPlayerGameConnection.java` | [`connection.rs`](connection.rs) |  |
| `connection/PaperPlayerLoginConnection.java` | [`connection.rs`](connection.rs) |  |
| `console/BrigadierCommandCompleter.java` | [`console.rs`](console.rs) |  |
| `console/BrigadierCommandHighlighter.java` | [`console.rs`](console.rs) |  |
| `console/BrigadierCompletionMatcher.java` | [`console.rs`](console.rs) |  |
| `console/BrigadierConsoleParser.java` | [`console.rs`](console.rs) |  |
| `datapack/DynamicBuiltinPack.java` | [`datapack.rs`](datapack.rs) |  |
| `datapack/DynamicBuiltinPacks.java` | [`datapack.rs`](datapack.rs) |  |
| `datapack/PaperDatapack.java` | [`datapack.rs`](datapack.rs) |  |
| `datapack/PaperDatapackManager.java` | [`datapack.rs`](datapack.rs) |  |
| `datapack/PaperDatapackRegistrar.java` | [`datapack.rs`](datapack.rs) |  |
| `datapack/PaperDiscoveredDatapack.java` | [`datapack.rs`](datapack.rs) |  |
| `datapack/PluginPackSource.java` | [`datapack.rs`](datapack.rs) |  |
| `dialog/PaperDialog.java` | [`dialog.rs`](dialog.rs) |  |
| `dialog/PaperDialogResponseView.java` | [`dialog.rs`](dialog.rs) |  |
| `entity/PaperBucketable.java` | [`entity.rs`](entity.rs) |  |
| `entity/PaperLeashable.java` | [`entity.rs`](entity.rs) |  |
| `entity/PaperPlayerGiveResult.java` | [`entity.rs`](entity.rs) |  |
| `entity/PaperPlayerPostEffects.java` | [`entity.rs`](entity.rs) |  |
| `entity/PaperSchoolableFish.java` | [`entity.rs`](entity.rs) |  |
| `entity/PaperShearable.java` | [`entity.rs`](entity.rs) |  |
| `entity/activation/ActivationType.java` | [`entity.rs`](entity.rs) |  |
| `entity/poi/PaperPoiSearchResult.java` | [`entity.rs`](entity.rs) |  |
| `entity/poi/PaperPoiType.java` | [`entity.rs`](entity.rs) |  |
| `event/player/PaperPlayerCustomClickEvent.java` | [`dialog.rs`](dialog.rs) |  |
| `event/player/package-info.java` | [`dialog.rs`](dialog.rs) | Package nullability is represented by Rust types. |
| `inventory/PaperInventoryCustomHolderContainer.java` | [`inventory.rs`](inventory.rs) |  |
| `log/CustomLogManager.java` | [`logging.rs`](logging.rs) |  |
| `log/LogManagerShutdownThread.java` | [`logging.rs`](logging.rs) |  |
| `log/LoggerShutdown.java` | [`logging.rs`](logging.rs) |  |
| `logging/SysoutCatcher.java` | [`logging.rs`](logging.rs) |  |
| `network/ChannelInitializeListener.java` | [`network.rs`](network.rs) |  |
| `network/ChannelInitializeListenerHolder.java` | [`network.rs`](network.rs) |  |
| `network/ConnectionEvent.java` | [`network.rs`](network.rs) |  |
| `persistence/PaperPersistentDataContainerView.java` | [`persistence.rs`](persistence.rs) |  |
| `persistence/PaperPersistentDataKey.java` | [`persistence.rs`](persistence.rs) |  |
| `potion/PaperPotionBrewer.java` | [`potion.rs`](potion.rs) |  |
| `potion/PaperPotionMix.java` | [`potion.rs`](potion.rs) |  |
| `profile/MutablePropertyMap.java` | [`profile.rs`](profile.rs) |  |
| `profile/PaperFilledProfileCache.java` | [`profile.rs`](profile.rs) |  |
| `raytracing/PositionedRayTraceConfigurationBuilderImpl.java` | [`raytracing.rs`](raytracing.rs) |  |
| `tag/PaperPostFlattenTagRegistrar.java` | [`tag.rs`](tag.rs) |  |
| `tag/PaperPreFlattenTagRegistrar.java` | [`tag.rs`](tag.rs) |  |
| `tag/PaperTagListenerManager.java` | [`tag.rs`](tag.rs) |  |
| `tag/TagEventConfig.java` | [`tag.rs`](tag.rs) |  |
| `threadedregions/scheduler/FallbackRegionScheduler.java` | [`bridge.rs`](bridge.rs) |  |
| `util/AtomicFiles.java` | [`util_support.rs`](util_support.rs) |  |
| `util/CountingOps.java` | [`util_support.rs`](util_support.rs) |  |
| `util/Hashing.java` | [`util_support.rs`](util_support.rs) |  |
| `util/Holderable.java` | [`util_support.rs`](util_support.rs) | Reference/direct representation and serialization mapping. |
| `util/IntervalledCounter.java` | [`util.rs`](util.rs) |  |
| `util/JsonObjectWrapper.java` | [`util_support.rs`](util_support.rs) |  |
| `util/OldEnumHolderable.java` | [`util_support.rs`](util_support.rs) |  |
| `util/PaperCacheDir.java` | [`util_support.rs`](util_support.rs) |  |
| `util/PaperCodecs.java` | [`util_support.rs`](util_support.rs) | Tri-state and lenient optional conversion. Registry-file and metadata encoding use host codecs. |
| `util/PaperScoreboardFormat.java` | [`util_support.rs`](util_support.rs) |  |
| `util/SafeAutoClosable.java` | [`util_support.rs`](util_support.rs) |  |
| `util/ServerEnvironment.java` | [`util_support.rs`](util_support.rs) | Root/admin policy accepts host identity facts. The JVM AWT dependency probe has no Rust implementation. |
| `util/ServerStopRejectedExecutionException.java` | [`util_support.rs`](util_support.rs) |  |
| `util/ServerWorkerThread.java` | [`util_support.rs`](util_support.rs) | Worker naming and Rust thread spawn. |
| `util/StackWalkerUtil.java` | [`util_support.rs`](util_support.rs) | Plugin lookup takes a caller-provided frame iterator. |
| `util/StringPool.java` | [`util.rs`](util.rs) |  |
| `util/TraceUtil.java` | [`util_support.rs`](util_support.rs) | Current-thread Rust backtraces. |
| `util/concurrent/ScalingThreadPool.java` | [`util_support.rs`](util_support.rs) | Grow-first queue policy. The concrete executor is supplied by the Rust host. |
| `util/converter/CodecConverter.java` | [`util_support.rs`](util_support.rs) |  |
| `util/converter/Converter.java` | [`util_support.rs`](util_support.rs) |  |
| `util/converter/Converters.java` | [`util_support.rs`](util_support.rs) | Bidirectional collection conversion. Host registry conversion supplies holder and entity lookups. |
| `util/converter/package-info.java` | [`util_support.rs`](util_support.rs) | Package nullability is represented by Rust types. |
| `util/sanitizer/ItemComponentSanitizer.java` | [`sanitizer.rs`](sanitizer.rs) |  |
| `util/sanitizer/ItemObfuscationBinding.java` | [`sanitizer.rs`](sanitizer.rs) |  |
| `util/sanitizer/ItemObfuscationSession.java` | [`sanitizer.rs`](sanitizer.rs) |  |
| `util/sanitizer/OversizedItemComponentSanitizer.java` | [`sanitizer.rs`](sanitizer.rs) |  |
| `world/PaperWorldLoader.java` | [`world.rs`](world.rs) | Startup ordering and per-dimension worldgen selection. Rust host supplies native storage and level creation. |
| `world/damagesource/PaperCombatEntryWrapper.java` | [`world.rs`](world.rs) |  |
| `world/damagesource/PaperCombatTrackerWrapper.java` | [`world.rs`](world.rs) | Borrowed combat-entry view and handle-based delegation. |
| `world/flag/PaperFeatureDependent.java` | [`world.rs`](world.rs) |  |
| `world/flag/PaperFeatureFlagProviderImpl.java` | [`world.rs`](world.rs) |  |
| `world/migration/LegacyCraftBukkitWorldMigration.java` | [`world.rs`](world.rs) | Ordered legacy import and file migration. The host handles data-fixer decoding, saved-data commits, and source-world handle cleanup. |
| `world/migration/VanillaWorldMigration.java` | [`world.rs`](world.rs) | Ordered Vanilla import and file migration. The host handles data-fixer decoding and saved-data commits. |
| `world/migration/WorldFolderMigration.java` | [`world.rs`](world.rs) |  |
| `world/migration/WorldMigrationContext.java` | [`world.rs`](world.rs) |  |
| `world/migration/WorldMigrationSupport.java` | [`world.rs`](world.rs) | Path and file operations. Native level-data codec and legacy PDC conversion remain host operations. |
| `world/saveddata/PaperWorldMetadata.java` | [`world.rs`](world.rs) |  |
| `world/saveddata/PaperWorldPDC.java` | [`world.rs`](world.rs) |  |
| `world/worldgen/OptionallyFlatBedrockCondition.java` | [`world.rs`](world.rs) |  |
| `util/MCUtil.java` | [`util.rs`](util.rs) | Distances, positions, chunk spiral, collection adapters, and client interaction prediction. |

## Host boundary

The crate owns connection and cookie state, packet buffers, datapack selection, profiles, and persistent data. Host adapters supply loaded blocks, entity and world handles, protocol delivery, registry values, resource and saved-data codecs, and event dispatch. The module can be compiled directly with `rustc --edition 2024 --test mod.rs`.

## Verification

- The pinned Java bit reader and writer produced the packed-storage bytes used by the Rust tests. The pinned Java obfuscation loop ran with a fixed xorshift seed and fixture chunk and palette adapters. CRC-32 values for modes 1, 2, and 3 are `b5af2c2f`, `c336cd11`, and `b2a401ef`.
- The Canvas Java runtime produced the build string, chunk spiral, distance, edge check, datapack insertion order, and profile-property output used by the Rust tests. Canvas rejects plugin datapack toggles before pack lookup. The Paper ordering test exercises the insertion policy separately.

## Created Rust files

| File | Lines |
| --- | ---: |
| [`advancement.rs`](advancement.rs) | 26 |
| [`antixray.rs`](antixray.rs) | 576 |
| [`block.rs`](block.rs) | 67 |
| [`bridge.rs`](bridge.rs) | 436 |
| [`build_info.rs`](build_info.rs) | 173 |
| [`connection.rs`](connection.rs) | 379 |
| [`console.rs`](console.rs) | 198 |
| [`datapack.rs`](datapack.rs) | 333 |
| [`dialog.rs`](dialog.rs) | 67 |
| [`entity.rs`](entity.rs) | 200 |
| [`inventory.rs`](inventory.rs) | 135 |
| [`logging.rs`](logging.rs) | 125 |
| [`mod.rs`](mod.rs) | 62 |
| [`network.rs`](network.rs) | 70 |
| [`persistence.rs`](persistence.rs) | 358 |
| [`potion.rs`](potion.rs) | 70 |
| [`profile.rs`](profile.rs) | 477 |
| [`profile_texture.rs`](profile_texture.rs) | 270 |
| [`raytracing.rs`](raytracing.rs) | 104 |
| [`sanitizer.rs`](sanitizer.rs) | 209 |
| [`tag.rs`](tag.rs) | 138 |
| [`tests.rs`](tests.rs) | 964 |
| [`util.rs`](util.rs) | 240 |
| [`util_support.rs`](util_support.rs) | 459 |
| [`world.rs`](world.rs) | 765 |
| Total | 6,901 |

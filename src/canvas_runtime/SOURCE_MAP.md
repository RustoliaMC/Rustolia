# Canvas runtime source map

Canvas commit `0cb80d2cc5bbbf1d3c9eb4cbd5052cc912f0437f` targets Minecraft Java 26.3 and protocol 777. Each row maps a Rust file to its Canvas Java sources. The Java package paths are relative to `io/canvasmc/canvas`. The pinned tree stores the generated sources in `canvas-server/minecraft-patches/base/` and the other sources in `canvas-server/src/main/java/`.

Package annotations map to Rust module boundaries and explicit `Option` and `Result` types. The standalone module uses the Rust standard library. Scheduler backends, the Spark platform, owner-thread world operations, version lookup, and YAML composition enter through host adapters. The configuration module owns declaration order, comment compilation, node reconciliation, and YAML emission. Tick ownership checks follow Canvas, and the scoped re-entry guard is an additional Rust API.

| Rust file | Lines | Canvas Java sources |
| --- | ---: | --- |
| [configuration/mod.rs](configuration/mod.rs) | 659 | `configuration/FieldOrderPropertyUtils.java`, `configuration/Part.java`, `configuration/Resolver.java`, `configuration/Token.java`, `configuration/Undocumented.java`, `configuration/package-info.java` |
| [configuration/style.rs](configuration/style.rs) | 94 | `configuration/Style.java` |
| [configuration/validation.rs](configuration/validation.rs) | 72 | `configuration/validation/package-info.java` |
| [spark/mod.rs](spark/mod.rs) | 164 | `spark/FoliaPlatformInfo.java`, `spark/FoliaSparkPlugin.java`, `spark/package-info.java` |
| [spark/plugin.rs](spark/plugin.rs) | 45 | `spark/plugin/AbstractFoliaChunkInfo.java`, `spark/plugin/ChunkRegionCenter.java`, `spark/plugin/package-info.java` |
| [spark/provider/mod.rs](spark/provider/mod.rs) | 45 | `spark/provider/FoliaClassSourceLookup.java`, `spark/provider/FoliaPlayerPingProvider.java`, `spark/provider/package-info.java` |
| [spark/provider/server_config.rs](spark/provider/server_config.rs) | 208 | `spark/provider/FoliaServerConfigProvider.java` |
| [spark/provider/world_info.rs](spark/provider/world_info.rs) | 424 | `spark/provider/FoliaWorldInfoProvider.java` |
| [threadedregions/mod.rs](threadedregions/mod.rs) | 237 | `threadedregions/SchedulerRegistry.java`, `threadedregions/package-info.java`, `threadedregions/ticket/package-info.java` |
| [threadedregions/command/mod.rs](threadedregions/command/mod.rs) | 175 | `threadedregions/command/ExecutionCallbacks.java`, `threadedregions/command/package-info.java` |
| [threadedregions/command/functionals.rs](threadedregions/command/functionals.rs) | 24 | `threadedregions/command/functionals/CSEBiConsumer.java`, `threadedregions/command/functionals/CSEFunction.java`, `threadedregions/command/functionals/CSERunnable.java`, `threadedregions/command/functionals/CSESupplier.java`, `threadedregions/command/functionals/CSETriObject2IntFunction.java`, `threadedregions/command/functionals/package-info.java` |
| [threadedregions/profiler.rs](threadedregions/profiler.rs) | 497 | `threadedregions/profiler/ByNameThreadGrouper.java`, `threadedregions/profiler/RegionScheduleHandlePinner.java`, `threadedregions/profiler/RegionThreadDumper.java`, `threadedregions/profiler/package-info.java` |
| [threadedregions/scheduler/mod.rs](threadedregions/scheduler/mod.rs) | 4 | `threadedregions/scheduler/package-info.java` |
| [threadedregions/scheduler/callback.rs](threadedregions/scheduler/callback.rs) | 193 | `threadedregions/scheduler/callback/AffinitySchedulerCallbacks.java`, `threadedregions/scheduler/callback/NoOpCallbacks.java`, `threadedregions/scheduler/callback/SchedulerCallbacks.java`, `threadedregions/scheduler/callback/package-info.java` |
| [threadedregions/world/entities.rs](threadedregions/world/entities.rs) | 16 | `threadedregions/world/entities/EntityMoveOutOfRegionException.java`, `threadedregions/world/entities/package-info.java` |
| [threadedregions/world/mod.rs](threadedregions/world/mod.rs) | 5 | `threadedregions/world/package-info.java`, `threadedregions/world/scores/package-info.java` |
| [util/mod.rs](util/mod.rs) | 490 | `util/CollectingList.java`, `util/CpuInfoReport.java`, `util/ServerLocation.java`, `util/SilentLogger.java`, `util/StringSuggestionProvider.java`, `util/Util.java`, `util/migration/package-info.java`, `util/package-info.java` |
| [util/codecs.rs](util/codecs.rs) | 158 | `util/Codecs.java` |
| [util/references.rs](util/references.rs) | 316 | `util/CanonicalReference.java`, `util/LockedReference.java`, `util/WeakConcurrentCollection.java` |
| [util/tick_guard.rs](util/tick_guard.rs) | 143 | `util/TickGuard.java` |
| [util/map.rs](util/map.rs) | 397 | `util/map/ActivityArrayMap.java`, `util/map/ActivityBitSet.java`, `util/map/BehaviorControlArraySet.java`, `util/map/package-info.java` |
| [util/version.rs](util/version.rs) | 260 | `util/version/CanvasVersionFetcher.java` |
| [world/block.rs](world/block.rs) | 186 | `world/block/SleepUntilTimeBlockEntityTickInvoker.java`, `world/block/SleepingBlockEntity.java`, `world/block/package-info.java` |
| [world/chunk_system.rs](world/chunk_system.rs) | 738 | `world/chunk_system/BalancedChunkSystem.java`, `world/chunk_system/ChunkSystemExecutor.java`, `world/chunk_system/StreamGroup.java`, `world/chunk_system/package-info.java` |
| [world/mod.rs](world/mod.rs) | 6 | `world/chunk/package-info.java`, `world/package-info.java` |
| [mod.rs](mod.rs) | 19 | `commands/package-info.java`, `subcommands/package-info.java` |

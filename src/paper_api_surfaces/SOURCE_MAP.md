# Paper API source coverage

This module targets Canvas `0cb80d2cc5bbbf1d3c9eb4cbd5052cc912f0437f` with Paper
`1f0289c0fb4ee09305f07053638e58b2a015975c` and Minecraft 26.3. The 130 Java paths
below come from the `unmapped` rows in `parity/inventory/implementation.tsv`.
Paths are relative to `paper-api/src/main/java/io/papermc/paper/`.

The 26 `package-info.java` entries correspond to Rust module boundaries and nullability
expressed with `Option`. Java implementation records are represented by the associated
Rust value types. Java service-loaded interfaces take explicit Rust host implementations.

## Inventory

| Rust module | Java sources |
| --- | --- |
| `advancement.rs` | `advancement/AdvancementDisplay.java`<br>`advancement/package-info.java` |
| `annotation.rs` | `annotation/DoNotUse.java`<br>`annotation/GeneratedClass.java`<br>`annotation/MinecraftVersionDependent.java`<br>`annotation/package-info.java` |
| `ban.rs` | `ban/BanListType.java`<br>`ban/BanListTypeImpl.java`<br>`ban/package-info.java` |
| `block.rs` | `block/BlockPredicate.java`<br>`block/LockableTileState.java`<br>`block/MovingPiston.java`<br>`block/TileStateInventoryHolder.java`<br>`block/bed/BedEnterAction.java`<br>`block/bed/BedEnterActionBridge.java`<br>`block/bed/BedRuleResultImpl.java`<br>`block/bed/package-info.java`<br>`block/fluid/FluidData.java`<br>`block/fluid/package-info.java`<br>`block/fluid/type/FallingFluidData.java`<br>`block/fluid/type/FlowingFluidData.java`<br>`block/fluid/type/package-info.java`<br>`block/pot/PotPatternType.java`<br>`block/pot/PotPatternTypes.java`<br>`block/pot/package-info.java` |
| `brigadier.rs` | `brigadier/PaperBrigadier.java`<br>`brigadier/package-info.java` |
| `build_info.rs` | `ServerBuildInfo.java` |
| `chat.rs` | `chat/ViewerUnawareImpl.java`<br>`chat/package-info.java` |
| `configuration.rs` | `configuration/ServerConfiguration.java`<br>`configuration/package-info.java` |
| `connection.rs` | `connection/PlayerConnection.java`<br>`connection/PlayerLoginConnection.java`<br>`connection/ReadablePlayerCookieConnection.java`<br>`connection/WritablePlayerCookieConnection.java`<br>`connection/package-info.java` |
| `datapack.rs` | `datapack/Datapack.java`<br>`datapack/DatapackManager.java`<br>`datapack/DatapackRegistrar.java`<br>`datapack/DatapackSource.java`<br>`datapack/DatapackSourceImpl.java`<br>`datapack/DiscoveredDatapack.java` |
| `dialog/mod.rs` | `dialog/Dialog.java`<br>`dialog/DialogResponseView.java`<br>`dialog/package-info.java` |
| `enchantments.rs` | `enchantments/EnchantmentRarity.java`<br>`enchantments/package-info.java` |
| `entity.rs` | `entity/Bucketable.java`<br>`entity/CollarColorable.java`<br>`entity/EntitySerializationFlag.java`<br>`entity/Frictional.java`<br>`entity/Leashable.java`<br>`entity/LookAnchor.java`<br>`entity/PlayerGiveResult.java`<br>`entity/PlayerPostEffects.java`<br>`entity/RemovalReason.java`<br>`entity/SchoolableFish.java`<br>`entity/Shearable.java`<br>`entity/poi/PoiSearchResult.java`<br>`entity/poi/PoiType.java`<br>`entity/poi/PoiTypes.java`<br>`entity/poi/package-info.java` |
| `internal.rs` | `InternalAPIBridge.java` |
| `inventory.rs` | `inventory/ItemRarity.java`<br>`inventory/package-info.java`<br>`inventory/tooltip/TooltipContext.java`<br>`inventory/tooltip/TooltipContextImpl.java`<br>`inventory/tooltip/package-info.java` |
| `item.rs` | `item/MapPostProcessing.java`<br>`item/package-info.java` |
| `math.rs` | `math/Angle.java`<br>`math/AngleImpl.java`<br>`math/BlockPosition.java`<br>`math/BlockPositionImpl.java`<br>`math/FinePosition.java`<br>`math/FinePositionImpl.java`<br>`math/Rotation.java`<br>`math/RotationImpl.java`<br>`math/Rotations.java`<br>`math/RotationsImpl.java`<br>`math/package-info.java` |
| `mod.rs` | `package-info.java` |
| `persistence.rs` | `persistence/PersistentDataContainerView.java`<br>`persistence/PersistentDataKey.java`<br>`persistence/PersistentDataViewHolder.java`<br>`persistence/package-info.java` |
| `potion.rs` | `potion/PotionMix.java`<br>`potion/PredicateRecipeChoice.java`<br>`potion/SuspiciousEffectEntry.java`<br>`potion/SuspiciousEffectEntryImpl.java` |
| `raytracing.rs` | `raytracing/BlockCollisionMode.java`<br>`raytracing/PositionedRayTraceConfigurationBuilder.java`<br>`raytracing/RayTraceTarget.java`<br>`raytracing/package-info.java` |
| `scheduler/tick.rs` | `threadedregions/scheduler/GlobalRegionScheduler.java` |
| `scoreboard.rs` | `scoreboard/numbers/BlankFormatImpl.java`<br>`scoreboard/numbers/FixedFormat.java`<br>`scoreboard/numbers/FixedFormatImpl.java`<br>`scoreboard/numbers/NumberFormat.java`<br>`scoreboard/numbers/StyledFormat.java`<br>`scoreboard/numbers/StyledFormatImpl.java` |
| `tag.rs` | `tag/BaseTag.java`<br>`tag/EntitySetTag.java`<br>`tag/EntityTags.java`<br>`tag/PostFlattenTagRegistrar.java`<br>`tag/PreFlattenTagRegistrar.java`<br>`tag/TagEntry.java`<br>`tag/TagEntryImpl.java` |
| `text.rs` | `text/Filtered.java`<br>`text/PaperComponents.java`<br>`text/package-info.java` |
| `threadedregions.rs` | `threadedregions/RegionizedServerInitEvent.java`<br>`threadedregions/package-info.java` |
| `util.rs` | `util/BoundChecker.java`<br>`util/JarManifests.java`<br>`util/Tick.java`<br>`util/TransformingRandomAccessList.java` |
| `world.rs` | `world/MoonPhase.java`<br>`world/chunk/ChunkGenerationState.java`<br>`world/chunk/package-info.java`<br>`world/damagesource/CombatEntry.java`<br>`world/damagesource/CombatTracker.java`<br>`world/damagesource/FallLocationType.java`<br>`world/damagesource/FallLocationTypeImpl.java`<br>`world/flag/FeatureDependant.java`<br>`world/flag/FeatureFlagProvider.java`<br>`world/flag/FeatureFlagSetHolder.java`<br>`world/flag/package-info.java`<br>`world/package-info.java` |

## Additional requested contracts

- `scheduler/` includes `ScheduledTask`, `AsyncScheduler`, `RegionScheduler` and `EntityScheduler`.
  The adapter takes region ownership and tick notifications from its host. The async
  scheduler uses a wall clock independently of those ticks.
- `dialog/` includes the action, body, input and type definitions from `registry/data/dialog/`,
  plus the response view over a typed NBT compound.
- `math.rs`, `connection.rs`, `entity.rs`, and `chat.rs` include the requested
  `Position`, configuration connection, teleport flags, renderer, and signed-message contracts.

## Reference checks

- The Paper position records use Bukkit's narrowing floor conversion and preserve raw
  yaw and pitch. Location normalization applies yaw wrap and pitch clamping separately.
- Canvas's region-threading patch owns location timers by chunk and drains region work
  before location and entity timers. Entity timers follow the entity. The pinned
  location scheduler leaves a repeating task in `CANCELLED_RUNNING` when cancelled
  during a callback while its plugin remains enabled. Global, entity, and async tasks
  transition from that state to `CANCELLED`.
- `CraftRegionAccessor` reads the dimension's moon-phase environment attribute in 26.3.
  The default Overworld timeline advances a phase every 24,000 ticks. Paper's
  `MoonPhase.getPhase` uses Java's signed remainder.
- `CraftEntity` maps Paper's relative teleport flags to vanilla velocity bits.
  The pinned Canvas async path loads the destination and carries passengers.
  Its transition ignores the optional API flags.
- The dialog API uses the pinned Paper builders and vanilla defaults for width, text
  length, option selection, and after-action validation. The reconfiguration adapter
  queues a return-to-world request and enters play when the host advances the phase.
- Canvas disallows datapack toggles on the region-threaded server and treats the
  Paper and Folia brands as compatible in `ServerBuildInfoImpl`.

## Rust files

| File | Lines |
| --- | ---: |
| `advancement.rs` | 45 |
| `annotation.rs` | 9 |
| `ban.rs` | 41 |
| `block.rs` | 253 |
| `brigadier.rs` | 21 |
| `build_info.rs` | 251 |
| `chat.rs` | 94 |
| `configuration.rs` | 4 |
| `connection.rs` | 595 |
| `datapack.rs` | 303 |
| `dialog/action.rs` | 162 |
| `dialog/input.rs` | 257 |
| `dialog/mod.rs` | 382 |
| `dialog/variable_chars.rs` | 401 |
| `enchantments.rs` | 13 |
| `entity.rs` | 282 |
| `internal.rs` | 133 |
| `inventory.rs` | 44 |
| `item.rs` | 5 |
| `math.rs` | 314 |
| `mod.rs` | 133 |
| `persistence.rs` | 384 |
| `potion.rs` | 141 |
| `raytracing.rs` | 121 |
| `scheduler/asynchronous.rs` | 279 |
| `scheduler/mod.rs` | 34 |
| `scheduler/task.rs` | 229 |
| `scheduler/tick.rs` | 679 |
| `scoreboard.rs` | 47 |
| `tag.rs` | 400 |
| `tests.rs` | 972 |
| `text.rs` | 195 |
| `threadedregions.rs` | 9 |
| `util.rs` | 246 |
| `world.rs` | 168 |
| **Total (35 Rust files)** | **7,646** |
